//! The connection's test-only hooks, behind [`crate::test_support`]: kill the running server by
//! its handle, cut one call off once its request is written (roadmap 1.7 plan, Phase 2.1's
//! diagnostic, D1, D4 and D5), and have stopped servers take their time to exit. Compiled only
//! with the `test-support` feature, which only this crate's dev-dependency on itself turns on, so
//! the daemon binary never contains them.

#![cfg(feature = "test-support")]

use std::pin::Pin;
use std::sync::Mutex;
use std::task::{Context, Poll};
use std::time::Duration;

use tokio::io::AsyncWrite;
use tokio::sync::watch;

use super::ToolReply;
use crate::tools::StudioTool;

/// What a cut call did, for the test that asked for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CutReport {
    /// The tool whose call was cut.
    pub tool: StudioTool,
    /// Whether the request reached the server's stdin before the cut. `false` only if the
    /// connection broke before it could be written.
    pub request_written: bool,
    /// Milliseconds from asking for the call to its request being written.
    pub written_after_ms: u64,
    /// Milliseconds from the request being written to the server being killed.
    pub cut_after_ms: u64,
    /// The server's answer, if it came before the cut. The call still fails as if the answer
    /// was lost: the case "Studio answered, BetterStudio never received it".
    pub answer_before_cut: Option<ToolReply>,
    /// The process ID of the server that was killed.
    pub killed_pid: Option<u32>,
}

/// The hooks' state, one per connection.
#[derive(Debug)]
pub(super) struct Hooks {
    /// Newlines written to the current server's stdin so far: one per JSON-RPC frame.
    written: watch::Sender<u64>,
    /// The next call to cut: which tool, and how long after its request is written.
    cut: Mutex<Option<(StudioTool, Duration)>>,
    /// What the last cut did.
    last: Mutex<Option<CutReport>>,
    /// How much longer a server that is stopped runs before it is killed.
    linger: Mutex<Duration>,
    /// Told when those servers are to go now.
    go: watch::Sender<()>,
}

impl Default for Hooks {
    fn default() -> Self {
        Self {
            written: watch::Sender::new(0),
            cut: Mutex::new(None),
            last: Mutex::new(None),
            linger: Mutex::default(),
            go: watch::Sender::new(()),
        }
    }
}

impl Hooks {
    /// Arms a cut for the next call to `tool`.
    pub(super) fn arm(&self, tool: StudioTool, after: Duration) {
        *self.cut.lock().unwrap_or_else(|e| e.into_inner()) = Some((tool, after));
        *self.last.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// The armed cut's delay, if it is for `tool`, disarming it.
    pub(super) fn take(&self, tool: StudioTool) -> Option<Duration> {
        let mut cut = self.cut.lock().unwrap_or_else(|e| e.into_inner());
        match *cut {
            Some((armed, after)) if armed == tool => {
                *cut = None;
                Some(after)
            }
            _ => None,
        }
    }

    pub(super) fn record(&self, report: CutReport) {
        *self.last.lock().unwrap_or_else(|e| e.into_inner()) = Some(report);
    }

    pub(super) fn last(&self) -> Option<CutReport> {
        self.last.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub(super) fn linger(&self, time: Duration) {
        *self.linger.lock().unwrap_or_else(|e| e.into_inner()) = time;
    }

    /// Done once a server that is stopped now has run for as much longer as it is to.
    pub(super) fn lingers(&self) -> impl Future<Output = ()> + use<> {
        let time = *self.linger.lock().unwrap_or_else(|e| e.into_inner());
        let mut go = self.go.subscribe();
        async move {
            tokio::select! {
                () = tokio::time::sleep(time) => {}
                _ = go.changed() => {}
            }
        }
    }

    pub(super) fn go(&self) {
        self.go.send_replace(());
    }

    pub(super) fn subscribe(&self) -> watch::Receiver<u64> {
        self.written.subscribe()
    }

    /// Wraps a new server's stdin so every frame written to it is counted.
    pub(super) fn watch<W>(&self, inner: W) -> Watched<W> {
        Watched {
            inner,
            written: self.written.clone(),
        }
    }
}

/// A server's stdin that counts the newlines written through it.
pub(super) struct Watched<W> {
    inner: W,
    written: watch::Sender<u64>,
}

impl<W: AsyncWrite + Unpin> AsyncWrite for Watched<W> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        let polled = Pin::new(&mut self.inner).poll_write(cx, buf);
        if let Poll::Ready(Ok(n)) = &polled {
            let lines = buf[..*n].iter().filter(|b| **b == b'\n').count() as u64;
            if lines > 0 {
                self.written.send_modify(|count| *count += lines);
            }
        }
        polled
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}
