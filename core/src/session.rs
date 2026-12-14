//! Agent sessions: one per connection, in memory only, never surviving a restart (spec §23,
//! decision 0003 rule 8, decision 0006 rule 8).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::SystemTime;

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
}

/// The access a session gets: the lower of what it asked for and the project's `max_access`
/// (decision 0006 rule 8).
pub fn granted_access(asked: AccessLevel, max_access: AccessLevel) -> AccessLevel {
    asked.min(max_access)
}

/// The open sessions, in memory only.
#[derive(Debug, Default)]
pub struct SessionTable {
    sessions: Mutex<HashMap<SessionId, Arc<Session>>>,
}

impl SessionTable {
    /// An empty table.
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<SessionId, Arc<Session>>> {
        // A panic while holding the lock leaves the map itself intact, so keep going.
        self.sessions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Opens a session on `project` with a new ID. Refuses with `invalid_request` if another open
    /// session has a project with the same ID in a different folder (a copied project folder,
    /// decision 0006 rule 6), and checks the `file` entries of `scope` against the project's
    /// roots (`path_outside_project`).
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
        let mut sessions = self.lock();
        let clash = sessions.values().any(|open| {
            open.project_id() == project.id() && open.project.folder() != project.folder()
        });
        if clash {
            return Err(OperationError {
                code: ErrorCode::InvalidRequest,
                message: "another folder with the same project ID is already open; this folder \
                          is probably a copy: delete its .betterstudio/project.json and \
                          initialise it again to give it its own ID"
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
        });
        sessions.insert(session.id.clone(), Arc::clone(&session));
        Ok(session)
    }

    /// The open session with this ID.
    pub fn get(&self, id: &SessionId) -> Option<Arc<Session>> {
        self.lock().get(id).cloned()
    }

    /// Ends a session. Returns whether it was open.
    pub fn close(&self, id: &SessionId) -> bool {
        self.lock().remove(id).is_some()
    }

    /// The IDs of the open sessions, in no particular order.
    pub fn ids(&self) -> Vec<SessionId> {
        self.lock().keys().cloned().collect()
    }

    /// How many sessions are open.
    pub fn len(&self) -> usize {
        self.lock().len()
    }

    /// Whether no session is open.
    pub fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }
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
}
