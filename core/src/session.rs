//! Agent sessions: one per connection, in memory only, never surviving a restart (spec §23,
//! decision 0003 rule 8, decision 0006 rule 8), and control connections, which are not sessions.
//!
//! The session table also holds the daemon's "stopping" latch: once the daemon is stopping, it
//! opens no new session. [`SessionTable::stop_if_alone`] checks that a session is the only one
//! open and sets the latch under one lock, so two sessions can never both find themselves alone
//! and a session opened at the same moment can't be stopped from under (decision 0006 rule 5).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::SystemTime;

use betterstudio_adapter_studio::AgentRevisions;
use betterstudio_protocol::{
    AccessLevel, ErrorCode, OperationError, ProjectId, ResourceRef, SessionId,
};

use crate::permissions::{self, FILE_KIND};
use crate::project::Project;

/// Who opened a session, as the client said in its handshake.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientInfo {
    /// The client's name, such as `betterstudio-cli`.
    pub name: String,
    /// The client's version.
    pub version: String,
}

/// One agent session: its ID, project, granted access and scope.
#[derive(Debug)]
pub struct Session {
    id: SessionId,
    project: Arc<Project>,
    access: AccessLevel,
    scope: Vec<ResourceRef>,
    client: ClientInfo,
    started: SystemTime,
    revisions: AgentRevisions,
}

impl Session {
    /// The session's ID, a v4 UUID.
    pub fn id(&self) -> &SessionId {
        &self.id
    }

    /// The project the session works on.
    pub fn project(&self) -> &Arc<Project> {
        &self.project
    }

    /// The project's ID.
    pub fn project_id(&self) -> &ProjectId {
        self.project.id()
    }

    /// The access level granted: the lower of what the client asked for and the project's
    /// `max_access`.
    pub fn access(&self) -> AccessLevel {
        self.access
    }

    /// The resources the session may touch; empty means the whole project.
    pub fn scope(&self) -> &[ResourceRef] {
        &self.scope
    }

    /// Who opened it.
    pub fn client(&self) -> &ClientInfo {
        &self.client
    }

    /// When it was opened.
    pub fn started(&self) -> SystemTime {
        self.started
    }

    /// The last revision of each Studio instance this session was given: its own baseline (spec
    /// §23, decision 0014 rule 6). The Studio adapter fills it and compares with it.
    pub fn revisions(&self) -> &AgentRevisions {
        &self.revisions
    }
}

/// The access a session gets: the lower of what it asked for and the project's `max_access`
/// (decision 0006 rule 8).
pub fn granted_access(asked: AccessLevel, max_access: AccessLevel) -> AccessLevel {
    asked.min(max_access)
}

/// A control connection (decision 0006 rules 4 and 8): opened by a `control_hello`, it names no
/// project, isn't a session, isn't in the [`SessionTable`] and isn't counted among the open
/// sessions. It may run only `daemon.*` operations. It guards against accidents, not attacks:
/// any process of the same OS user can open one, or kill the daemon outright.
#[derive(Debug)]
pub struct ControlConnection {
    id: SessionId,
    client: ClientInfo,
    started: SystemTime,
}

impl ControlConnection {
    /// A control connection with a new ID.
    pub fn new(client: ClientInfo) -> Self {
        Self {
            id: new_session_id(),
            client,
            started: SystemTime::now(),
        }
    }

    /// Its ID, which every request on it carries as `session`.
    pub fn id(&self) -> &SessionId {
        &self.id
    }

    /// Who opened it.
    pub fn client(&self) -> &ClientInfo {
        &self.client
    }

    /// When it was opened.
    pub fn started(&self) -> SystemTime {
        self.started
    }
}

/// The open sessions, in memory only, and whether the daemon is stopping.
#[derive(Debug, Default)]
pub struct SessionTable {
    inner: Mutex<Inner>,
}

#[derive(Debug, Default)]
struct Inner {
    sessions: HashMap<SessionId, Arc<Session>>,
    /// Set once the daemon is stopping; never cleared. While set, [`SessionTable::open`]
    /// refuses.
    stopping: bool,
}

/// The refusal for a hello that arrives once the daemon is stopping.
pub fn stopping_error() -> OperationError {
    OperationError {
        code: ErrorCode::NotConnected,
        message: "the daemon is stopping and opens no new connections; start it again, then \
                  reconnect"
            .to_string(),
        resource: None,
        details: None,
        retriable: true,
    }
}

impl SessionTable {
    /// An empty table.
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        // A panic while holding the lock leaves the map itself intact, so keep going.
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Opens a session on `project` with a new ID. Refuses with `not_connected` once the daemon
    /// is stopping ([`stopping_error`]), with `invalid_request` if another open session has a
    /// project with the same ID in a different folder (a copied project folder, decision 0006
    /// rule 6), and checks the `file` entries of `scope` against the project's roots
    /// (`path_outside_project`).
    pub fn open(
        &self,
        project: Arc<Project>,
        asked: AccessLevel,
        scope: Vec<ResourceRef>,
        client: ClientInfo,
    ) -> Result<Arc<Session>, OperationError> {
        for entry in scope
            .iter()
            .filter(|entry| entry.kind.as_str() == FILE_KIND)
        {
            permissions::resolve_file_entry(&project, entry)?;
        }
        let mut inner = self.lock();
        if inner.stopping {
            return Err(stopping_error());
        }
        let clash = inner.sessions.values().any(|open| {
            open.project_id() == project.id() && open.project.folder() != project.folder()
        });
        if clash {
            return Err(OperationError {
                code: ErrorCode::InvalidRequest,
                message: "another folder with the same project ID is already open; this folder \
                          is probably a copy: delete its .betterstudio/project.json and its \
                          .betterstudio/evidence.db (the original's evidence), and initialise it \
                          again to give it its own ID"
                    .to_string(),
                resource: None,
                details: None,
                retriable: false,
            });
        }
        let session = Arc::new(Session {
            id: new_session_id(),
            access: granted_access(asked, project.max_access()),
            project,
            scope,
            client,
            started: SystemTime::now(),
            revisions: AgentRevisions::new(),
        });
        inner
            .sessions
            .insert(session.id.clone(), Arc::clone(&session));
        Ok(session)
    }

    /// The open session with this ID.
    pub fn get(&self, id: &SessionId) -> Option<Arc<Session>> {
        self.lock().sessions.get(id).cloned()
    }

    /// Ends a session. Returns whether it was open.
    pub fn close(&self, id: &SessionId) -> bool {
        self.lock().sessions.remove(id).is_some()
    }

    /// The IDs of the open sessions, in no particular order.
    pub fn ids(&self) -> Vec<SessionId> {
        self.lock().sessions.keys().cloned().collect()
    }

    /// How many sessions are open.
    pub fn len(&self) -> usize {
        self.lock().sessions.len()
    }

    /// Who opened each open session and the access it was granted, sorted by name, version and
    /// access. The names are the clients' own words (decision 0013 rule 8).
    pub fn clients(&self) -> Vec<(ClientInfo, AccessLevel)> {
        let mut clients: Vec<_> = self
            .lock()
            .sessions
            .values()
            .map(|session| (session.client.clone(), session.access))
            .collect();
        clients.sort_by(|(a, x), (b, y)| (&a.name, &a.version, x).cmp(&(&b.name, &b.version, y)));
        clients
    }

    /// Whether no session is open.
    pub fn is_empty(&self) -> bool {
        self.lock().sessions.is_empty()
    }

    /// Marks the daemon as stopping: from now on [`SessionTable::open`] refuses. Sessions already
    /// open stay open until their connections close.
    pub fn stop(&self) {
        self.lock().stopping = true;
    }

    /// Whether the daemon is stopping, so no new session or control connection is opened.
    pub fn is_stopping(&self) -> bool {
        self.lock().stopping
    }

    /// Whether `id` is the only open session, so it may stop the daemon (decision 0006 rule 5).
    /// `Ok` if it is; otherwise `permission_denied` saying how many other sessions are open. For
    /// a dry run: a real stop must use [`SessionTable::stop_if_alone`], since another session
    /// may open in between.
    pub fn check_alone(&self, id: &SessionId) -> Result<(), OperationError> {
        alone(&self.lock(), id)
    }

    /// Stops the daemon's table if `id` is the only open session: the check and setting the
    /// stopping latch happen under one lock, so no session can open in between, and two
    /// sessions can never both find themselves alone. `Ok` if the daemon is now stopping
    /// (including when it already was); `permission_denied` otherwise, with the table unchanged.
    /// The caller then sets the shutdown flag.
    pub fn stop_if_alone(&self, id: &SessionId) -> Result<(), OperationError> {
        let mut inner = self.lock();
        if !inner.stopping {
            alone(&inner, id)?;
            inner.stopping = true;
        }
        Ok(())
    }
}

/// `Ok` if `id` is the only open session in `inner`.
fn alone(inner: &Inner, id: &SessionId) -> Result<(), OperationError> {
    let others = inner.sessions.keys().filter(|open| *open != id).count();
    if others == 0 && inner.sessions.contains_key(id) {
        return Ok(());
    }
    let what = if others == 1 {
        "1 other session is open".to_string()
    } else {
        format!("{others} other sessions are open")
    };
    Err(OperationError {
        message: format!(
            "{what} on this daemon, so this session may not stop it; a project session may \
             stop the daemon only when it is the only one open. Close the others, or stop it \
             from a control connection (the CLI's `daemon stop`)"
        ),
        // Once the other sessions close, the same request can succeed.
        retriable: true,
        ..permissions::denied("")
    })
}

fn new_session_id() -> SessionId {
    SessionId::parse(uuid::Uuid::new_v4().to_string()).expect("a UUID is a valid session ID")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::project::InitOptions;
    use betterstudio_protocol::{ResourceId, ResourceKind};
    use tempfile::TempDir;

    pub(crate) fn client() -> ClientInfo {
        ClientInfo {
            name: "test-client".to_string(),
            version: "0.0.0".to_string(),
        }
    }

    /// A temporary project with `src/main.luau`, opened.
    pub(crate) fn project(max_access: AccessLevel) -> (TempDir, Arc<Project>) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("src").join("main.luau"), "print(1)").unwrap();
        let options = InitOptions {
            roots: Vec::new(),
            max_access,
        };
        let project = Arc::new(Project::init(dir.path(), options).unwrap());
        (dir, project)
    }

    pub(crate) fn file(id: &str) -> ResourceRef {
        ResourceRef {
            kind: ResourceKind::parse(FILE_KIND).unwrap(),
            id: ResourceId::parse(id).unwrap(),
        }
    }

    #[test]
    fn two_opens_give_different_session_ids() {
        let (_dir, project) = project(AccessLevel::ReadWrite);
        let table = SessionTable::new();
        let a = table
            .open(
                Arc::clone(&project),
                AccessLevel::ReadWrite,
                vec![],
                client(),
            )
            .unwrap();
        let b = table
            .open(project, AccessLevel::ReadOnly, vec![], client())
            .unwrap();
        assert_ne!(a.id(), b.id());
        assert_eq!(table.len(), 2);
        assert!(uuid::Uuid::parse_str(a.id().as_str()).is_ok());
    }

    #[test]
    fn read_write_asked_against_max_access_read_only_gives_read_only() {
        let (_dir, project) = project(AccessLevel::ReadOnly);
        let table = SessionTable::new();
        let session = table
            .open(project, AccessLevel::ReadWrite, vec![], client())
            .unwrap();
        assert_eq!(session.access(), AccessLevel::ReadOnly);
        assert_eq!(
            granted_access(AccessLevel::ReadOnly, AccessLevel::ReadWrite),
            AccessLevel::ReadOnly
        );
        assert_eq!(
            granted_access(AccessLevel::ReadWrite, AccessLevel::ReadWrite),
            AccessLevel::ReadWrite
        );
    }

    #[test]
    fn get_and_close() {
        let (_dir, project) = project(AccessLevel::ReadWrite);
        let table = SessionTable::new();
        let session = table
            .open(project, AccessLevel::ReadWrite, vec![], client())
            .unwrap();
        assert_eq!(table.get(session.id()).unwrap().id(), session.id());
        assert!(table.close(session.id()));
        assert!(table.get(session.id()).is_none());
        assert!(!table.close(session.id()));
        assert!(table.is_empty());
    }

    #[test]
    fn a_copied_project_folder_is_refused_while_the_original_is_open() {
        let (dir, original) = project(AccessLevel::ReadWrite);
        let copy = tempfile::tempdir().unwrap();
        std::fs::create_dir(copy.path().join(".betterstudio")).unwrap();
        std::fs::copy(
            dir.path().join(".betterstudio").join("project.json"),
            copy.path().join(".betterstudio").join("project.json"),
        )
        .unwrap();
        let copied = Arc::new(Project::open(copy.path()).unwrap());
        assert_eq!(copied.id(), original.id());

        let table = SessionTable::new();
        let first = table
            .open(original, AccessLevel::ReadWrite, vec![], client())
            .unwrap();
        let err = table
            .open(
                Arc::clone(&copied),
                AccessLevel::ReadWrite,
                vec![],
                client(),
            )
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidRequest);
        // Deleting only project.json would leave the original's evidence, which the store refuses
        // once the copy has its own ID (decision 0012 rule 8).
        for file in [".betterstudio/project.json", ".betterstudio/evidence.db"] {
            assert!(err.message.contains(file), "{file}: {}", err.message);
        }

        // Once the original's sessions end, the copy may open.
        table.close(first.id());
        table
            .open(copied, AccessLevel::ReadWrite, vec![], client())
            .unwrap();
    }

    #[test]
    fn a_scope_with_a_file_outside_the_project_is_refused() {
        let (_dir, project) = project(AccessLevel::ReadWrite);
        let table = SessionTable::new();
        let err = table
            .open(
                project,
                AccessLevel::ReadWrite,
                vec![file("../elsewhere")],
                client(),
            )
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::PathOutsideProject);
        assert!(table.is_empty());
    }
    #[test]
    fn the_only_session_may_stop_and_then_nothing_opens() {
        let (_dir, project) = project(AccessLevel::ReadWrite);
        let table = SessionTable::new();
        let only = table
            .open(
                Arc::clone(&project),
                AccessLevel::ReadWrite,
                vec![],
                client(),
            )
            .unwrap();
        table.check_alone(only.id()).unwrap();
        assert!(!table.is_stopping());
        table.stop_if_alone(only.id()).unwrap();
        assert!(table.is_stopping());
        let err = table
            .open(project, AccessLevel::ReadOnly, vec![], client())
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::NotConnected);
        assert!(err.message.contains("stopping"), "{err:?}");
        assert_eq!(table.len(), 1);
        // Asking again once stopping is fine.
        table.stop_if_alone(only.id()).unwrap();
    }

    #[test]
    fn a_session_with_others_open_may_not_stop_and_the_table_stays_open() {
        let (_dir, project) = project(AccessLevel::ReadWrite);
        let table = SessionTable::new();
        let a = table
            .open(
                Arc::clone(&project),
                AccessLevel::ReadWrite,
                vec![],
                client(),
            )
            .unwrap();
        let b = table
            .open(
                Arc::clone(&project),
                AccessLevel::ReadOnly,
                vec![],
                client(),
            )
            .unwrap();
        for check in [SessionTable::check_alone, SessionTable::stop_if_alone] {
            let err = check(&table, a.id()).unwrap_err();
            assert_eq!(err.code, ErrorCode::PermissionDenied);
            assert!(err.message.contains("1 other session is open"), "{err:?}");
            assert!(err.retriable);
        }
        assert!(!table.is_stopping());
        table
            .open(
                Arc::clone(&project),
                AccessLevel::ReadOnly,
                vec![],
                client(),
            )
            .unwrap();
        // Once the others close, it is alone.
        let ids = table.ids();
        for id in ids.iter().filter(|id| *id != a.id()) {
            table.close(id);
        }
        assert!(table.get(b.id()).is_none());
        table.stop_if_alone(a.id()).unwrap();
        assert!(table.is_stopping());
    }

    #[test]
    fn a_session_not_in_the_table_is_never_alone() {
        let (_dir, project) = project(AccessLevel::ReadWrite);
        let table = SessionTable::new();
        let gone = table
            .open(project, AccessLevel::ReadWrite, vec![], client())
            .unwrap();
        table.close(gone.id());
        assert!(table.stop_if_alone(gone.id()).is_err());
        assert!(!table.is_stopping());
    }

    #[test]
    fn stop_refuses_new_sessions() {
        let (_dir, project) = project(AccessLevel::ReadWrite);
        let table = SessionTable::new();
        table.stop();
        assert!(table.is_stopping());
        let err = table
            .open(project, AccessLevel::ReadWrite, vec![], client())
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::NotConnected);
        assert!(table.is_empty());
    }

    /// The race decision 0006 rule 5 rules out: a lone session stopping the daemon while another
    /// session opens. Whichever takes the lock first wins; never both, never neither.
    #[test]
    fn stopping_while_alone_and_opening_a_new_session_never_both_succeed() {
        let (_dir, project) = project(AccessLevel::ReadWrite);
        let (mut stopped, mut opened) = (0, 0);
        for _ in 0..500 {
            let table = Arc::new(SessionTable::new());
            let lone = table
                .open(
                    Arc::clone(&project),
                    AccessLevel::ReadWrite,
                    vec![],
                    client(),
                )
                .unwrap();
            let start = Arc::new(std::sync::Barrier::new(2));
            let stopper = {
                let (table, start) = (Arc::clone(&table), Arc::clone(&start));
                std::thread::spawn(move || {
                    start.wait();
                    table.stop_if_alone(lone.id()).is_ok()
                })
            };
            let opener = {
                let (table, start, project) =
                    (Arc::clone(&table), Arc::clone(&start), Arc::clone(&project));
                std::thread::spawn(move || {
                    start.wait();
                    table
                        .open(project, AccessLevel::ReadWrite, vec![], client())
                        .is_ok()
                })
            };
            let did_stop = stopper.join().unwrap();
            let did_open = opener.join().unwrap();
            assert!(
                did_stop != did_open,
                "stop {did_stop}, open {did_open}: exactly one must win"
            );
            assert_eq!(table.is_stopping(), did_stop);
            assert_eq!(table.len(), if did_open { 2 } else { 1 });
            stopped += usize::from(did_stop);
            opened += usize::from(did_open);
        }
        assert_eq!(stopped + opened, 500);
    }

    #[test]
    fn two_lone_looking_sessions_can_not_both_stop() {
        // Two sessions each asking to stop at once: neither is alone, so neither may.
        let (_dir, project) = project(AccessLevel::ReadWrite);
        for _ in 0..200 {
            let table = Arc::new(SessionTable::new());
            let open = || {
                table
                    .open(
                        Arc::clone(&project),
                        AccessLevel::ReadWrite,
                        vec![],
                        client(),
                    )
                    .unwrap()
            };
            let (a, b) = (open(), open());
            let start = Arc::new(std::sync::Barrier::new(2));
            let stop = |session: Arc<Session>| {
                let (table, start) = (Arc::clone(&table), Arc::clone(&start));
                std::thread::spawn(move || {
                    start.wait();
                    table.stop_if_alone(session.id()).is_ok()
                })
            };
            let (ta, tb) = (stop(a), stop(b));
            assert!(!ta.join().unwrap() && !tb.join().unwrap());
            assert!(!table.is_stopping());
        }
    }

    #[test]
    fn a_control_connection_is_not_a_session() {
        let table = SessionTable::new();
        let control = ControlConnection::new(client());
        assert!(uuid::Uuid::parse_str(control.id().as_str()).is_ok());
        assert_eq!(control.client(), &client());
        assert!(table.is_empty());
        assert!(table.get(control.id()).is_none());
        assert_ne!(ControlConnection::new(client()).id(), control.id());
    }
}
