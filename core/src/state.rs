//! Daemon-wide state that operations can see: its version, start time, sessions and the shutdown
//! flag (decision 0006 rules 5 and 9).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::session::SessionTable;

/// The daemon's version, as `daemon.status` and the handshake report it.
pub const DAEMON_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Set once when someone asks the daemon to stop (`daemon.shutdown`, Ctrl-C, SIGTERM). The
/// daemon's run loop reads it with [`ShutdownFlag::is_requested`] or registers a callback with
/// [`ShutdownFlag::on_request`], for example to wake an async task.
#[derive(Default)]
pub struct ShutdownFlag {
    requested: AtomicBool,
    listeners: Mutex<Vec<Box<dyn Fn() + Send + Sync>>>,
}

impl std::fmt::Debug for ShutdownFlag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShutdownFlag")
            .field("requested", &self.is_requested())
            .finish_non_exhaustive()
    }
}

impl ShutdownFlag {
    /// Asks the daemon to stop. The first call runs every listener; later calls do nothing.
    pub fn request(&self) {
        if !self.requested.swap(true, Ordering::SeqCst) {
            let listeners = self
                .listeners
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            for listener in listeners.iter() {
                listener();
            }
        }
    }

    /// Whether a stop was asked for.
    pub fn is_requested(&self) -> bool {
        self.requested.load(Ordering::SeqCst)
    }

    /// Runs `listener` when a stop is asked for, or now if one already was.
    pub fn on_request(&self, listener: impl Fn() + Send + Sync + 'static) {
        let mut listeners = self
            .listeners
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if self.is_requested() {
            drop(listeners);
            listener();
        } else {
            listeners.push(Box::new(listener));
        }
    }
}

/// What the whole daemon shares.
#[derive(Debug)]
pub struct DaemonState {
    started: Instant,
    sessions: Arc<SessionTable>,
    shutdown: ShutdownFlag,
}

impl DaemonState {
    /// State for a daemon starting now, with these sessions.
    pub fn new(sessions: Arc<SessionTable>) -> Self {
        Self {
            started: Instant::now(),
            sessions,
            shutdown: ShutdownFlag::default(),
        }
    }

    /// When the daemon started.
    pub fn started(&self) -> Instant {
        self.started
    }

    /// The open sessions.
    pub fn sessions(&self) -> &Arc<SessionTable> {
        &self.sessions
    }

    /// The shutdown flag.
    pub fn shutdown(&self) -> &ShutdownFlag {
        &self.shutdown
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn shutdown_listeners_run_once() {
        let flag = ShutdownFlag::default();
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&calls);
        flag.on_request(move || {
            counted.fetch_add(1, Ordering::SeqCst);
        });
        assert!(!flag.is_requested());
        flag.request();
        flag.request();
        assert!(flag.is_requested());
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        let late = Arc::clone(&calls);
        flag.on_request(move || {
            late.fetch_add(1, Ordering::SeqCst);
        });
        assert_eq!(
            calls.load(Ordering::SeqCst),
            2,
            "a late listener runs at once"
        );
    }
}
