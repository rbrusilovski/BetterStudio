//! Waiting for a tool's run (roadmap 2A): cancelling it, and saying that it still runs.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use betterstudio_protocol::{OperationDescriptor, Request};

use super::read_timeout;
use crate::client::{Client, ClientError, RawResult};

/// How often a front door says that a tool still runs.
pub const PROGRESS_EVERY: Duration = Duration::from_secs(5);

/// How far a tool's run is: the time it has taken. A tool doesn't say more about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    /// The tool's name.
    pub tool: String,
    /// How many seconds it has run.
    pub seconds: u32,
    /// Its time limit, in seconds.
    pub limit_seconds: u32,
}

impl std::fmt::Display for Progress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            tool,
            seconds,
            limit_seconds,
        } = self;
        write!(
            f,
            "{tool} is still running after {seconds} s (it may take up to {limit_seconds} s)"
        )
    }
}

/// Sends `request`, for the tool `descriptor` describes, and waits for its result. Once `cancel`
/// is done, the daemon is asked to stop the run, and the result says how it ended (decision 0017).
/// Until then, `tell` hears every [`PROGRESS_EVERY`] that `tool` still runs: the same one, or the
/// one that the operation runs for a skill.
///
/// Only for a tool: a daemon that has tools knows `cancel`, and nothing else can be cancelled.
pub async fn call_tool<Told: Future<Output = ()>>(
    client: &mut Client,
    request: &Request,
    descriptor: &OperationDescriptor,
    tool: &OperationDescriptor,
    cancel: impl Future<Output = ()>,
    tell: impl Fn(Progress) -> Told,
) -> Result<RawResult, ClientError> {
    let cancelled = AtomicBool::new(false);
    let cancel = async {
        cancel.await;
        cancelled.store(true, Ordering::Relaxed);
    };
    let limits = tool.tool.as_ref().map(|facts| facts.limits);
    let telling = async {
        let mut seconds = 0;
        loop {
            tokio::time::sleep(PROGRESS_EVERY).await;
            seconds += PROGRESS_EVERY.as_secs() as u32;
            if let Some(limits) = limits
                && !cancelled.load(Ordering::Relaxed)
            {
                tell(Progress {
                    tool: tool.name.to_string(),
                    seconds,
                    limit_seconds: limits.time_seconds,
                })
                .await;
            }
        }
    };
    tokio::select! {
        biased;
        answer = client.call_raw_until(request, read_timeout(Some(descriptor)), cancel) => answer,
        () = telling => unreachable!("it goes on until the answer is there"),
    }
}
