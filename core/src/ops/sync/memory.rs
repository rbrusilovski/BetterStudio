//! What the daemon remembers about script files between operations, in memory only (decision
//! 0009 rules 8, 9 and 11): nothing here is persisted, and a restart forgets it (decision 0012
//! rule 13).
//!
//! Per project:
//! - each file's **last observed state**, with the file revision it was seen at and when, for
//!   `sync.status` (rule 11);
//! - each file **this daemon wrote** with `sync.write_script` and hasn't yet seen in Studio: the
//!   revision it wrote and digests of the normalised texts it replaced, for rule 8's "behind"
//!   check (Studio still holding a replaced text means the sync tool hasn't delivered yet, not
//!   that someone edited Studio). A second write made while Studio is still behind the first
//!   keeps the first's replaced texts as well as its own, so Studio catching up one write at a
//!   time is still lag (PR 16 review, must-fix 1);
//!
//! And each file's **turn**, which keeps one write's file check, Studio check and rename together
//! (rule 9 step 5; decision 0014 rule 9): one write at a time per file, first come first served,
//! while writes to other files go on. The wait for Studio runs outside it.
//!
//! Paths are relative to the project folder, with `/`; on Windows and macOS, whose usual file
//! systems ignore case, they are compared without case, by the evidence store's one rule
//! (`betterstudio_verification::fold_file`, decision 0012 rule 9).

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, MutexGuard};
use std::time::{Instant, SystemTime};

use betterstudio_protocol::{ProjectId, Revision};
use betterstudio_verification::fold_file;

use crate::turns::{NoTurn, Turn, Turns};

/// One file's last observed state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    /// The state's name, as `sync.check` reports it (`written`, `synced`, `integrated`, …).
    pub state: String,
    /// Why, when the state has a reason.
    pub reason: Option<String>,
    /// The file's revision when the state was seen; `None` when the file was absent.
    pub revision: Option<Revision>,
    /// When it was seen.
    pub at: SystemTime,
}

/// What the file held before a `sync.write_script` of this daemon replaced it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Prior {
    /// The write created the file.
    Created,
    /// The digest of the replaced text, normalised (`revision::normalised_digest`).
    Text(String),
    /// The replaced bytes weren't UTF-8, so Studio can't have held them.
    NotUtf8,
}

/// The most replaced texts one file's pending write keeps: older ones are dropped first, so an
/// agent writing a file many times while the sync tool is stopped can't grow memory without
/// bound. Dropping one only makes a very late sync tool look like a Studio edit, the safe side.
pub const MAX_PRIORS: usize = 16;

/// A write this daemon made that Studio hasn't been seen to have yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// The revision the write left the file at.
    pub revision: Revision,
    /// What Studio may still hold while it is behind: the text this write replaced (last) and,
    /// when this write followed earlier writes of this daemon that Studio hadn't got yet, the
    /// texts those replaced (oldest first). At most [`MAX_PRIORS`].
    pub priors: Vec<Prior>,
}

impl Written {
    /// A write that leaves the file at `revision`, replacing `replaced`, after the earlier
    /// pending writes' replaced texts `carried` (oldest first; empty when Studio wasn't behind
    /// an earlier write).
    pub fn new(revision: Revision, carried: Vec<Prior>, replaced: Prior) -> Self {
        let mut priors: Vec<Prior> = Vec::with_capacity(carried.len() + 1);
        for prior in carried.into_iter().chain(std::iter::once(replaced)) {
            priors.retain(|p| *p != prior);
            priors.push(prior);
        }
        if priors.len() > MAX_PRIORS {
            priors.drain(..priors.len() - MAX_PRIORS);
        }
        Self { revision, priors }
    }
}

#[derive(Debug, Default)]
struct ProjectScripts {
    seen: BTreeMap<String, (String, Seen)>,
    written: HashMap<String, Written>,
}

/// The daemon's script memory, for every project.
#[derive(Debug, Default)]
pub struct ScriptMemory {
    projects: Mutex<HashMap<ProjectId, ProjectScripts>>,
    file_turns: Turns<(ProjectId, String)>,
}

impl ScriptMemory {
    fn projects(&self) -> MutexGuard<'_, HashMap<ProjectId, ProjectScripts>> {
        self.projects.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The turn to write `path`, waited for until `until`. Hold it across a write's file check,
    /// Studio check and rename, and never across the wait for Studio.
    pub fn file_turn(
        &self,
        project: &ProjectId,
        path: &str,
        until: Instant,
    ) -> Result<Turn<'_, (ProjectId, String)>, NoTurn> {
        self.file_turns
            .take((project.clone(), fold_file(path)), Some(until))
    }

    /// Ends every wait for a file's turn: the daemon is stopping (decision 0014 rule 9).
    pub fn close(&self) {
        self.file_turns.close();
    }

    /// How many are in line to write `path`, the one whose turn it is included.
    #[cfg(any(test, feature = "test-support"))]
    pub fn in_line(&self, project: &ProjectId, path: &str) -> usize {
        self.file_turns.in_line(&(project.clone(), fold_file(path)))
    }

    /// Records the state `path` was seen in.
    pub fn observe(&self, project: &ProjectId, path: &str, seen: Seen) {
        self.projects()
            .entry(project.clone())
            .or_default()
            .seen
            .insert(fold_file(path), (path.to_string(), seen));
    }

    /// The last state `path` was seen in, if any.
    pub fn last_seen(&self, project: &ProjectId, path: &str) -> Option<Seen> {
        self.projects()
            .get(project)?
            .seen
            .get(&fold_file(path))
            .map(|(_, seen)| seen.clone())
    }

    /// Records that this daemon wrote `path`.
    pub fn record_write(&self, project: &ProjectId, path: &str, written: Written) {
        self.projects()
            .entry(project.clone())
            .or_default()
            .written
            .insert(fold_file(path), written);
    }

    /// The write this daemon made to `path` that Studio hasn't been seen to have, if any.
    pub fn pending_write(&self, project: &ProjectId, path: &str) -> Option<Written> {
        self.projects()
            .get(project)?
            .written
            .get(&fold_file(path))
            .cloned()
    }

    /// Forgets the pending write to `path` that left the file at `revision`: Studio has been
    /// seen to have it (or something else replaced it). Compare-and-clear: when the record is
    /// for another revision, a newer write recorded it after the caller looked, and it is kept,
    /// so a `sync.check` or a write finishing its wait can't erase a later write's prior texts.
    pub fn clear_write(&self, project: &ProjectId, path: &str, revision: &Revision) {
        if let Some(project) = self.projects().get_mut(project) {
            let key = fold_file(path);
            if project
                .written
                .get(&key)
                .is_some_and(|w| &w.revision == revision)
            {
                project.written.remove(&key);
            }
        }
    }
}

/// `at` as an RFC 3339 UTC time with milliseconds, such as `2026-12-16T09:30:00.250Z` (shared
/// with the Studio adapter's in-doubt records, so it lives in the protocol crate).
pub use betterstudio_protocol::time::rfc3339;

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn sync_memory_times_are_rfc3339() {
        let at = SystemTime::UNIX_EPOCH;
        assert_eq!(rfc3339(at), "1970-01-01T00:00:00.000Z");
        let at = SystemTime::UNIX_EPOCH + Duration::from_millis(1_797_401_026_928);
        assert_eq!(rfc3339(at), "2026-12-16T06:03:46.928Z");
        let leap = SystemTime::UNIX_EPOCH + Duration::from_secs(951_782_400);
        assert_eq!(rfc3339(leap), "2000-02-29T00:00:00.000Z");
    }

    #[test]
    fn sync_memory_keeps_states_and_writes_per_project() {
        let memory = ScriptMemory::default();
        let a = ProjectId::parse("project-a").unwrap();
        let b = ProjectId::parse("project-b").unwrap();
        let seen = Seen {
            state: "synced".into(),
            reason: Some("disabled".into()),
            revision: None,
            at: SystemTime::UNIX_EPOCH,
        };
        memory.observe(&a, "src/A.luau", seen.clone());
        assert_eq!(memory.last_seen(&a, "src/A.luau"), Some(seen));
        assert_eq!(memory.last_seen(&b, "src/A.luau"), None);
        let written = Written::new(
            betterstudio_adapter_filesystem::file_revision(b"x"),
            Vec::new(),
            Prior::Created,
        );
        memory.record_write(&a, "src/A.luau", written.clone());
        assert_eq!(
            memory.pending_write(&a, "src/A.luau"),
            Some(written.clone())
        );
        memory.clear_write(&a, "src/A.luau", &written.revision);
        assert_eq!(memory.pending_write(&a, "src/A.luau"), None);
        // One turn per file and project, by either spelling where the OS ignores case.
        let turn = |project, path| memory.file_turn(project, path, Instant::now());
        let held = turn(&a, "src/A.luau").unwrap();
        assert_eq!(turn(&a, "src/A.luau").unwrap_err(), NoTurn::TimedOut);
        let ignores_case = cfg!(any(windows, target_os = "macos"));
        assert_eq!(turn(&a, "SRC/a.luau").is_err(), ignores_case);
        assert!(turn(&a, "src/B.luau").is_ok());
        assert!(turn(&b, "src/A.luau").is_ok());
        drop(held);
        assert!(turn(&a, "src/A.luau").is_ok());
    }

    // PR 16 re-review nit: clearing is compare-and-clear. A check (or a write's wait) that
    // saw the first write delivered clears it only while the record is still that write's, so
    // a second write recorded in between keeps its prior texts.
    #[test]
    fn sync_memory_clearing_a_write_keeps_a_newer_one_recorded_in_between() {
        let memory = ScriptMemory::default();
        let a = ProjectId::parse("project-a").unwrap();
        let path = "src/A.luau";
        let first = Written::new(
            betterstudio_adapter_filesystem::file_revision(b"v1"),
            Vec::new(),
            Prior::Text("digest-v0".into()),
        );
        memory.record_write(&a, path, first.clone());
        // A sync.check reads the pending write, then Studio, and finds it delivered...
        let seen = memory.pending_write(&a, path).unwrap();
        assert_eq!(seen, first);
        // ...while a second write, made before Studio caught up, records its own.
        let second = Written::new(
            betterstudio_adapter_filesystem::file_revision(b"v2"),
            first.priors.clone(),
            Prior::Text("digest-v1".into()),
        );
        memory.record_write(&a, path, second.clone());
        // The check clears what it saw: the second write survives with its priors.
        memory.clear_write(&a, path, &seen.revision);
        assert_eq!(memory.pending_write(&a, path), Some(second.clone()));
        // Clearing for the second write's own revision forgets it; clearing an unknown path
        // or project is a no-op.
        memory.clear_write(&a, path, &second.revision);
        assert_eq!(memory.pending_write(&a, path), None);
        memory.clear_write(&a, path, &second.revision);
        let b = ProjectId::parse("project-b").unwrap();
        memory.clear_write(&b, path, &second.revision);
        assert_eq!(memory.pending_write(&b, path), None);
    }

    #[test]
    fn sync_memory_a_write_keeps_the_replaced_texts_it_follows_capped_oldest_first() {
        let rev = betterstudio_adapter_filesystem::file_revision(b"v2");
        let text = |n: usize| Prior::Text(format!("digest-{n}"));
        let first = Written::new(rev.clone(), Vec::new(), Prior::Created);
        assert_eq!(first.priors, vec![Prior::Created]);
        let second = Written::new(rev.clone(), first.priors.clone(), text(1));
        assert_eq!(second.priors, vec![Prior::Created, text(1)]);
        // A text written again moves to the end instead of being kept twice.
        let again = Written::new(rev.clone(), vec![text(1), text(2)], text(1));
        assert_eq!(again.priors, vec![text(2), text(1)]);
        let many: Vec<Prior> = (0..MAX_PRIORS + 5).map(text).collect();
        let capped = Written::new(rev, many, text(99));
        assert_eq!(capped.priors.len(), MAX_PRIORS);
        assert_eq!(capped.priors.last(), Some(&text(99)));
        assert_eq!(capped.priors[0], text(6));
    }
}
