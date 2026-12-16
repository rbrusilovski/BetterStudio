//! What the daemon remembers about script files between operations, in memory only (decision
//! 0009 rules 8, 9 and 11; nothing is persisted, 1.8 decides what to keep).
//!
//! Per project:
//! - each file's **last observed state**, with the file revision it was seen at and when, for
//!   `sync.status` (rule 11);
//! - each file **this daemon wrote** with `sync.write_script` and hasn't yet seen in Studio: the
//!   revision it wrote and a digest of the normalised text it replaced, for rule 8's "behind"
//!   check (Studio still holding the replaced text means the sync tool hasn't delivered yet,
//!   not that someone edited Studio);
//! - the **write lock** that keeps one write's file check and rename together (rule 9 step 5).
//!   The wait for Studio runs outside it.
//!
//! Paths are relative to the project folder, with `/`; on Windows and macOS, whose usual file
//! systems ignore case, they are compared without case.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::SystemTime;

use betterstudio_protocol::{ProjectId, Revision};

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

/// A write this daemon made that Studio hasn't been seen to have yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// The revision the write left the file at.
    pub revision: Revision,
    /// What it replaced.
    pub prior: Prior,
}

#[derive(Debug, Default)]
struct ProjectScripts {
    seen: BTreeMap<String, (String, Seen)>,
    written: HashMap<String, Written>,
    lock: Arc<Mutex<()>>,
}

/// The daemon's script memory, for every project.
#[derive(Debug, Default)]
pub struct ScriptMemory {
    projects: Mutex<HashMap<ProjectId, ProjectScripts>>,
}

/// How a path is compared on this OS.
fn key(path: &str) -> String {
    if cfg!(any(windows, target_os = "macos")) {
        path.to_lowercase()
    } else {
        path.to_string()
    }
}

impl ScriptMemory {
    fn projects(&self) -> MutexGuard<'_, HashMap<ProjectId, ProjectScripts>> {
        self.projects.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The project's write lock. Hold the returned mutex's guard across a write's file check and
    /// rename, and never across the wait for Studio.
    pub fn write_lock(&self, project: &ProjectId) -> Arc<Mutex<()>> {
        Arc::clone(&self.projects().entry(project.clone()).or_default().lock)
    }

    /// Records the state `path` was seen in.
    pub fn observe(&self, project: &ProjectId, path: &str, seen: Seen) {
        self.projects()
            .entry(project.clone())
            .or_default()
            .seen
            .insert(key(path), (path.to_string(), seen));
    }

    /// The last state `path` was seen in, if any.
    pub fn last_seen(&self, project: &ProjectId, path: &str) -> Option<Seen> {
        self.projects()
            .get(project)?
            .seen
            .get(&key(path))
            .map(|(_, seen)| seen.clone())
    }

    /// Records that this daemon wrote `path`.
    pub fn record_write(&self, project: &ProjectId, path: &str, written: Written) {
        self.projects()
            .entry(project.clone())
            .or_default()
            .written
            .insert(key(path), written);
    }

    /// The write this daemon made to `path` that Studio hasn't been seen to have, if any.
    pub fn pending_write(&self, project: &ProjectId, path: &str) -> Option<Written> {
        self.projects()
            .get(project)?
            .written
            .get(&key(path))
            .cloned()
    }

    /// Forgets the pending write to `path`: Studio has been seen to have it (or something else
    /// replaced it).
    pub fn clear_write(&self, project: &ProjectId, path: &str) {
        if let Some(project) = self.projects().get_mut(project) {
            project.written.remove(&key(path));
        }
    }
}

/// `at` as an RFC 3339 UTC time with milliseconds, such as `2026-12-16T09:30:00.250Z`.
pub fn rfc3339(at: SystemTime) -> String {
    let since = at
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    let secs = since.as_secs();
    let millis = since.subsec_millis();
    let days = i64::try_from(secs / 86_400).unwrap_or(0);
    let rest = secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{millis:03}Z",
        rest / 3600,
        (rest % 3600) / 60,
        rest % 60
    )
}

/// The proleptic Gregorian date of a count of days since 1970-01-01 (Howard Hinnant's
/// `civil_from_days`).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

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
        let written = Written {
            revision: betterstudio_adapter_filesystem::file_revision(b"x"),
            prior: Prior::Created,
        };
        memory.record_write(&a, "src/A.luau", written.clone());
        assert_eq!(memory.pending_write(&a, "src/A.luau"), Some(written));
        memory.clear_write(&a, "src/A.luau");
        assert_eq!(memory.pending_write(&a, "src/A.luau"), None);
        assert!(Arc::ptr_eq(&memory.write_lock(&a), &memory.write_lock(&a)));
        assert!(!Arc::ptr_eq(&memory.write_lock(&a), &memory.write_lock(&b)));
    }
}
