//! Daemon-wide state that operations can see: its version, start time, sessions and the shutdown
//! flag (decision 0006 rules 5 and 9).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use betterstudio_protocol::{OperationError, SessionId};
use betterstudio_verification::EvidenceStore;

use crate::ops::studio::StudioHost;
use crate::ops::sync::memory::ScriptMemory;
use crate::project::{CONFIG_DIR, Project};
use crate::session::SessionTable;
use crate::turns::Turns;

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
    started_at: std::time::SystemTime,
    daemon_run: String,
    sessions: Arc<SessionTable>,
    shutdown: ShutdownFlag,
    studio: StudioHost,
    scripts: Arc<ScriptMemory>,
    edit_turns: Arc<Turns<String>>,
}

impl DaemonState {
    /// State for a daemon starting now, with these sessions and a Studio adapter that launches
    /// Studio's server as this machine's environment says ([`StudioHost::from_env`]). However
    /// the shutdown flag gets set (`daemon.shutdown`, Ctrl-C, SIGTERM), the session table stops
    /// opening sessions too.
    pub fn new(sessions: Arc<SessionTable>) -> Self {
        Self::with_studio(sessions, StudioHost::from_env())
    }

    /// As [`DaemonState::new`], with this Studio adapter (decision 0007 rule 1: one per daemon).
    pub fn with_studio(sessions: Arc<SessionTable>, studio: StudioHost) -> Self {
        let shutdown = ShutdownFlag::default();
        let table = Arc::clone(&sessions);
        shutdown.on_request(move || table.stop());
        // Nobody waits in line any more once the daemon is stopping (0014 rules 5 and 9).
        let edit_turns = Arc::new(Turns::default());
        let scripts = Arc::new(ScriptMemory::default());
        let (edits, files) = (Arc::clone(&edit_turns), Arc::clone(&scripts));
        shutdown.on_request(move || {
            edits.close();
            files.close();
        });
        // A test run that is going ends its tests now and stops its playtest, well inside the time
        // requests in flight get (decision 0013 rule 4).
        shutdown.on_request(studio.adapter().wind_down_handle());
        // The daemon's run is its Studio adapter's run (decision 0010 rule 17): one source of
        // truth, so a revision's `<run>` and the `welcome`'s `daemon_run` can never disagree.
        let daemon_run = studio.adapter().run_id();
        Self {
            started: Instant::now(),
            started_at: std::time::SystemTime::now(),
            daemon_run,
            sessions,
            shutdown,
            studio,
            scripts,
            edit_turns,
        }
    }

    /// The daemon's Studio adapter. Nothing in it runs until a `studio.*` operation needs it.
    pub fn studio(&self) -> &StudioHost {
        &self.studio
    }

    /// What the daemon remembers about script files: last states, its own pending writes and
    /// whose turn it is to write each file (decision 0009 rules 8, 9 and 11, decision 0014 rule
    /// 9). In memory only.
    pub fn scripts(&self) -> &ScriptMemory {
        &self.scripts
    }

    /// `project`'s evidence store, `.betterstudio/evidence.db` in its folder, for its ID
    /// (decision 0012 rule 1). Touches nothing: each use of the store opens the file and closes it.
    pub fn evidence(&self, project: &Project) -> EvidenceStore {
        EvidenceStore::at(&project.folder().join(CONFIG_DIR), project.id())
    }

    /// Whose turn it is to edit in each Studio, by `studio_id` (decision 0014 rule 4). An
    /// operation takes its turn with [`Context::edit_turn`](crate::registry::Context::edit_turn).
    pub fn edit_turns(&self) -> &Turns<String> {
        &self.edit_turns
    }

    /// Stops the daemon for the project session `id`, only if it is the only session open
    /// (decision 0006 rule 5): the check and the session table's stopping latch are set under
    /// the table's lock ([`SessionTable::stop_if_alone`]), then the shutdown flag. Otherwise
    /// `permission_denied`, and nothing changes.
    pub fn shutdown_if_alone(&self, id: &SessionId) -> Result<(), OperationError> {
        self.sessions.stop_if_alone(id)?;
        self.shutdown.request();
        Ok(())
    }

    /// When the daemon started.
    pub fn started(&self) -> Instant {
        self.started
    }

    /// When the daemon started, by the wall clock, for people (`sync status`, decision 0010
    /// rule 21).
    pub fn started_at(&self) -> std::time::SystemTime {
        self.started_at
    }

    /// The daemon's run (decision 0010 rule 17): a v4 UUID as 32 lowercase hex digits, made
    /// when it starts and never reused. It is the Studio adapter's run, so it is also the
    /// `<run>` of every Studio revision this daemon issues. Evidence records and running notes
    /// keep it, so another run can tell which run made them (decision 0012 rules 2 and 12).
    pub fn daemon_run(&self) -> &str {
        &self.daemon_run
    }

    /// The open sessions.
    pub fn sessions(&self) -> &Arc<SessionTable> {
        &self.sessions
    }

    /// The shutdown flag. Setting it directly stops the daemon whatever sessions are open: for
    /// Ctrl-C, SIGTERM and control connections, never for a project session (use
    /// [`DaemonState::shutdown_if_alone`]).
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

    #[test]
    fn the_shutdown_flag_closes_the_session_table() {
        let state = DaemonState::new(Arc::new(SessionTable::new()));
        assert!(!state.sessions().is_stopping());
        state.shutdown().request();
        assert!(state.sessions().is_stopping());
    }
}
