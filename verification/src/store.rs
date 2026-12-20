//! The evidence store: `.betterstudio/evidence.db`, one append-only SQLite file per project
//! (decision 0012 rules 1, 8 and 9).
//!
//! - **Append-only:** triggers refuse every `UPDATE` and `DELETE` on `project`, `evidence`,
//!   `tested` and `stale` (`schema.sql`). Only `running` rows are ever deleted.
//! - **Opening:** each call opens its own connection and closes it, so nothing holds the project
//!   folder open on Windows. Before SQLite sees the file, `.betterstudio` must be a real folder,
//!   and `evidence.db` and its rollback journal `evidence.db-journal`, where they exist, regular
//!   files: a link, a junction or a folder is refused on every OS, because SQLite's no-follow
//!   flag (also set) does nothing on Windows, and SQLite rolls a hot journal back into the file
//!   before any check of ours runs. Then `trusted_schema=OFF`, `synchronous=FULL` and
//!   `journal_mode=DELETE`, and each use waits at most 2 s in all for other connections' locks.
//! - **Checking:** before anything else runs, an existing file's `application_id`,
//!   `user_version`, whole schema and project ID must be ours; otherwise the call fails and the
//!   file is left as it is. BetterStudio never repairs, moves or deletes it.
//! - **Marking:** one `IMMEDIATE` transaction marks older evidence stale first and saves the new
//!   records second, so a change never marks its own evidence (rule 9).
//!
//! Errors name `.betterstudio/evidence.db`, never an absolute path.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use betterstudio_protocol::{
    EvidenceId, EvidenceRecord, EvidenceResult, Operation, ProjectId, ResourceRef, StaleMark,
    StaleReason, Tested,
};
use rusqlite::{
    Connection, ErrorCode, OpenFlags, OptionalExtension, Transaction, TransactionBehavior, params,
};
use serde_json::Value;

/// The store's file name inside `.betterstudio`.
pub const EVIDENCE_FILE: &str = "evidence.db";
/// SQLite's rollback journal for [`EVIDENCE_FILE`], beside it.
const JOURNAL_FILE: &str = "evidence.db-journal";
/// How errors name the file: relative to the project folder, never an absolute path.
const SHOWN: &str = ".betterstudio/evidence.db";
/// `PRAGMA application_id`: "BSEV".
const APPLICATION_ID: i64 = 0x4253_4556;
/// `PRAGMA user_version`: the file format this build writes and reads.
const FORMAT: i64 = 1;
/// The tables, indexes and triggers of format [`FORMAT`].
const SCHEMA: &str = include_str!("schema.sql");
/// How long one use of the store waits for other connections' locks, in all and in real time,
/// before it gives up with [`StoreError::Busy`] (the busy timeout).
const BUSY_TIMEOUT: Duration = Duration::from_secs(2);
/// How often a waiting call tries the lock again.
const BUSY_RETRY: Duration = Duration::from_millis(10);
/// The whole of `sqlite_schema` as one text: every column of every entry, quoted, so no two
/// schemas give the same text.
const SCHEMA_TEXT: &str = "SELECT group_concat(quote(type) || ' ' || quote(name) || ' ' || \
     quote(tbl_name) || ' ' || quote(sql), char(10) ORDER BY name) FROM sqlite_schema";
/// The records [`Filter`] lets through, over `evidence e`: `?1` a result word, `?2` a folded file
/// path, each `NULL` for any.
const MATCHES: &str = "WHERE (?1 IS NULL OR e.result = ?1) AND (?2 IS NULL OR EXISTS \
     (SELECT 1 FROM tested t WHERE t.evidence = e.seq AND t.kind = 'file' AND t.resource = ?2))";

/// One project's evidence store. Holds only where the file is and whose it is: each call opens
/// its own connection and closes it.
#[derive(Debug, Clone)]
pub struct EvidenceStore {
    config_dir: PathBuf,
    project: ProjectId,
}

/// Something a change touched (decision 0012 rule 9). It marks every unmarked record that
/// tested the same resource (by kind and ID, a file's path compared as [`fold_file`] says), or
/// the same `studio_id` and `path` (compared without ASCII case, as Studio does).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Touched {
    /// What was touched.
    pub tested: Tested,
    /// Whether the change is known to be applied: the mark says `changed_by_operation` when it
    /// is, `may_have_changed` for an `unknown` outcome.
    pub certain: bool,
}

/// What one change saves, in one transaction: the marks it causes first, then its records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Batch {
    /// The operation that made the change, named in each mark.
    pub operation: Operation,
    /// When, for each mark: RFC 3339, UTC.
    pub at: String,
    /// What the change touched.
    pub touched: Vec<Touched>,
    /// The records to save.
    pub records: Vec<EvidenceRecord>,
    /// The change's running note (decision 0012 rule 12), deleted in the same transaction.
    pub finished: Option<i64>,
}

/// A saved record, with the mark that made it stale if it has one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    /// The record as it was saved.
    pub record: EvidenceRecord,
    /// The first mark it got. Nothing removes it.
    pub stale: Option<StaleMark>,
}

/// Which records [`EvidenceStore::list`] returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filter {
    /// Only records that tested this project-relative file, compared as [`fold_file`] says.
    pub file: Option<String>,
    /// Only records with this result.
    pub result: Option<EvidenceResult>,
    /// At most this many entries.
    pub limit: u32,
}

/// What [`EvidenceStore::list`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    /// The matching records, newest first, up to the filter's limit.
    pub entries: Vec<Stored>,
    /// How many records match the filter, past the limit too.
    pub total: u64,
}

/// Why the store couldn't be used. Its text names `.betterstudio/evidence.db`, never an absolute
/// path. In every case the file was left as it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    /// `.betterstudio` isn't a real folder, or `evidence.db` or its journal isn't a regular file
    /// (a link, a junction or a folder), so SQLite was never given the file.
    UnsafeFolder,
    /// The file belongs to another project.
    WrongProject,
    /// The file is damaged or isn't BetterStudio's, and why.
    Damaged(String),
    /// The file is in this newer format.
    NewerFormat(i64),
    /// Another connection held the file: the call waited 2 s in all for its lock.
    Busy,
    /// Anything else, such as a read-only or full disk, in words.
    Io(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::UnsafeFolder => write!(
                f,
                "{SHOWN} wasn't opened: .betterstudio, the file or its journal is a link or the \
                 wrong kind of entry"
            ),
            StoreError::WrongProject => write!(f, "{SHOWN} belongs to another project"),
            StoreError::Damaged(why) => write!(
                f,
                "{SHOWN} is damaged or isn't BetterStudio's ({why}); it was left as it is"
            ),
            StoreError::NewerFormat(found) => write!(
                f,
                "{SHOWN} is in format {found}; this build reads format {FORMAT}"
            ),
            StoreError::Busy => write!(
                f,
                "{SHOWN} is busy: another process held it for the {} s this call waits",
                BUSY_TIMEOUT.as_secs()
            ),
            StoreError::Io(why) => write!(f, "{SHOWN} couldn't be used: {why}"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<rusqlite::Error> for StoreError {
    fn from(err: rusqlite::Error) -> Self {
        match err.sqlite_error_code() {
            Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => StoreError::Busy,
            Some(ErrorCode::DatabaseCorrupt) => {
                StoreError::Damaged("SQLite found it malformed".to_string())
            }
            Some(ErrorCode::NotADatabase) => {
                StoreError::Damaged("it isn't an SQLite database".to_string())
            }
            _ => StoreError::Io(match err {
                // SQLite's description of the code, never rusqlite's message, which names the
                // full path when the file can't be opened.
                rusqlite::Error::SqliteFailure(code, _) => format!(
                    "{} (SQLite error {})",
                    rusqlite::ffi::code_to_str(code.extended_code.into()),
                    code.extended_code
                ),
                rusqlite::Error::InvalidPath(_) => "its path can't be given to SQLite".to_string(),
                other => other.to_string(),
            }),
        }
    }
}

/// What an opened file holds, once checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Found {
    /// Nothing at all: a file SQLite has just created.
    Empty,
    /// This project's evidence, in this build's format.
    Ours,
}

impl EvidenceStore {
    /// The store in `config_dir`, the project's `.betterstudio` folder, for `project`. Touches
    /// nothing.
    pub fn at(config_dir: &Path, project: &ProjectId) -> Self {
        Self {
            config_dir: config_dir.to_path_buf(),
            project: project.clone(),
        }
    }

    /// Saves one change's batch in one `IMMEDIATE` transaction: marks every unmarked record
    /// the change touched, then inserts its records, then deletes its running note. Creates the
    /// file when it doesn't exist.
    pub fn record(&self, batch: &Batch) -> Result<(), StoreError> {
        let (mut conn, file) = self.open_or_create()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if self.check(&tx, &file)? == Found::Empty {
            self.create(&tx)?;
        }
        for touched in &batch.touched {
            let mark = StaleMark {
                reason: if touched.certain {
                    StaleReason::ChangedByOperation
                } else {
                    StaleReason::MayHaveChanged
                },
                at: batch.at.clone(),
                operation: Some(batch.operation.clone()),
            };
            mark_touched(&tx, &touched.tested, &mark_json(&mark)?)?;
        }
        for record in &batch.records {
            insert(&tx, record)?;
        }
        if let Some(note) = batch.finished {
            tx.execute("DELETE FROM running WHERE id = ?1", [note])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The record with `id`, or `None` when the store doesn't hold it. Never creates the file.
    pub fn get(&self, id: &EvidenceId) -> Result<Option<Stored>, StoreError> {
        let Some((mut conn, file)) = self.open_existing()? else {
            return Ok(None);
        };
        let tx = conn.transaction()?;
        if self.check(&tx, &file)? == Found::Empty {
            return Ok(None);
        }
        let row: Option<(String, Option<String>)> = tx
            .query_row(
                "SELECT e.record, s.mark FROM evidence e LEFT JOIN stale s ON s.evidence = e.seq \
                 WHERE e.id = ?1",
                [id.as_str()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        row.map(|(record, mark)| stored(&record, mark.as_deref()))
            .transpose()
    }

    /// The records that match `filter`, newest first. Never creates the file.
    pub fn list(&self, filter: &Filter) -> Result<Page, StoreError> {
        let nothing = Page {
            entries: Vec::new(),
            total: 0,
        };
        let Some((mut conn, file)) = self.open_existing()? else {
            return Ok(nothing);
        };
        let tx = conn.transaction()?;
        if self.check(&tx, &file)? == Found::Empty {
            return Ok(nothing);
        }
        let result = filter.result.map(word).transpose()?;
        let file = filter.file.as_deref().map(fold_file);
        let total: i64 = tx.query_row(
            &format!("SELECT count(*) FROM evidence e {MATCHES}"),
            params![result, file],
            |row| row.get(0),
        )?;
        let mut statement = tx.prepare(&format!(
            "SELECT e.record, s.mark FROM evidence e LEFT JOIN stale s ON s.evidence = e.seq \
             {MATCHES} ORDER BY e.seq DESC LIMIT ?3"
        ))?;
        let rows = statement.query_map(params![result, file, filter.limit], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })?;
        let mut entries = Vec::new();
        for row in rows {
            let (record, mark) = row?;
            entries.push(stored(&record, mark.as_deref())?);
        }
        Ok(Page {
            entries,
            total: u64::try_from(total).unwrap_or(0),
        })
    }

    /// Marks the record with `id` stale. A record already marked keeps its first mark, and an
    /// ID the store doesn't hold marks nothing. Never creates the file.
    pub fn mark_stale(&self, id: &EvidenceId, mark: &StaleMark) -> Result<(), StoreError> {
        let Some((mut conn, file)) = self.open_existing()? else {
            return Ok(());
        };
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if self.check(&tx, &file)? == Found::Empty {
            return Ok(());
        }
        tx.execute(
            "INSERT INTO stale (evidence, mark) SELECT e.seq, ?2 FROM evidence e WHERE e.id = ?1 \
             AND NOT EXISTS (SELECT 1 FROM stale s WHERE s.evidence = e.seq)",
            params![id.as_str(), mark_json(mark)?],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Checks the folder, the file and its journal without opening anything (module docs).
    /// `None` when the folder doesn't exist; otherwise the file's path and whether it exists.
    fn locate(&self) -> Result<Option<(PathBuf, bool)>, StoreError> {
        match fs::symlink_metadata(&self.config_dir) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return Err(StoreError::UnsafeFolder),
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(io_error("check the .betterstudio folder", &err)),
        }
        // Resolve the links above `.betterstudio` (macOS's `/var`, for one), which SQLite's
        // no-follow flag would refuse, but not `.betterstudio` itself, so that flag still covers
        // it. On Windows the resolved path is a `\\?\` one, which has no 260-character limit.
        let (Some(parent), Some(name)) = (self.config_dir.parent(), self.config_dir.file_name())
        else {
            return Err(StoreError::UnsafeFolder);
        };
        let parent = if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        };
        let folder = fs::canonicalize(parent)
            .map_err(|err| io_error("find the project folder", &err))?
            .join(name);
        let file = folder.join(EVIDENCE_FILE);
        let exists = regular_or_absent(&file)?;
        regular_or_absent(&folder.join(JOURNAL_FILE))?;
        Ok(Some((file, exists)))
    }

    /// The file, opened, and its path, or `None` when it doesn't exist.
    fn open_existing(&self) -> Result<Option<(Connection, PathBuf)>, StoreError> {
        match self.locate()? {
            Some((file, true)) => Ok(Some((open(&file, false)?, file))),
            _ => Ok(None),
        }
    }

    /// The file, opened and created when it doesn't exist, and its path.
    fn open_or_create(&self) -> Result<(Connection, PathBuf), StoreError> {
        match self.locate()? {
            Some((file, _)) => Ok((open(&file, true)?, file)),
            None => Err(StoreError::Io(
                "the .betterstudio folder doesn't exist".to_string(),
            )),
        }
    }

    /// Checks that `file`, open in `conn`'s transaction, is this project's evidence in this
    /// build's format, before anything else runs. Reads only.
    fn check(&self, conn: &Connection, file: &Path) -> Result<Found, StoreError> {
        // The transaction's first read takes its lock (rolling back a hot journal first), so no
        // other connection can change the file from here on.
        let pages: i64 = conn.pragma_query_value(None, "page_count", |row| row.get(0))?;
        // A write transaction counts the page 1 SQLite makes in memory for an empty file, so an
        // empty file is told by its length too.
        let length = fs::symlink_metadata(file)
            .map_err(|err| io_error("check .betterstudio/evidence.db", &err))?
            .len();
        if pages == 0 || length == 0 {
            return Ok(Found::Empty);
        }
        let application_id: i64 =
            conn.pragma_query_value(None, "application_id", |row| row.get(0))?;
        if application_id != APPLICATION_ID {
            return Err(StoreError::Damaged(
                "it isn't a BetterStudio evidence file".to_string(),
            ));
        }
        let format: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if format > FORMAT {
            return Err(StoreError::NewerFormat(format));
        }
        if format != FORMAT {
            return Err(StoreError::Damaged(format!("it says format {format}")));
        }
        if schema_text(conn)?.as_deref() != Some(expected_schema()) {
            return Err(StoreError::Damaged(
                "its tables, indexes or triggers aren't the ones BetterStudio makes".to_string(),
            ));
        }
        let mut statement = conn.prepare("SELECT id FROM project")?;
        let ids = statement
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        match ids.as_slice() {
            [id] if id == self.project.as_str() => Ok(Found::Ours),
            [_] => Err(StoreError::WrongProject),
            _ => Err(StoreError::Damaged(
                "it doesn't name exactly one project".to_string(),
            )),
        }
    }

    /// Makes an empty file this project's store, inside the caller's transaction.
    fn create(&self, tx: &Transaction<'_>) -> Result<(), StoreError> {
        tx.pragma_update(None, "application_id", APPLICATION_ID)?;
        tx.pragma_update(None, "user_version", FORMAT)?;
        tx.execute_batch(SCHEMA)?;
        tx.execute(
            "INSERT INTO project (id) VALUES (?1)",
            [self.project.as_str()],
        )?;
        Ok(())
    }
}

/// A project path as this OS compares it: lowercased on Windows and macOS, whose file systems
/// ignore case by default, and unchanged elsewhere. The one rule for comparing project paths
/// (decision 0012 rule 9).
pub fn fold_file(path: &str) -> String {
    if cfg!(any(windows, target_os = "macos")) {
        path.to_lowercase()
    } else {
        path.to_string()
    }
}

/// Whether `path` is a regular file, `false` when nothing is there. Anything else (a link, a
/// junction, a folder) is [`StoreError::UnsafeFolder`].
fn regular_or_absent(path: &Path) -> Result<bool, StoreError> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => Ok(true),
        Ok(_) => Err(StoreError::UnsafeFolder),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(io_error("check the files in .betterstudio", &err)),
    }
}

/// Opens `file` with the store's flags and settings. Without `create`, a missing file isn't
/// made.
fn open(file: &Path, create: bool) -> Result<Connection, StoreError> {
    let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_NO_MUTEX
        | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    if create {
        flags |= OpenFlags::SQLITE_OPEN_CREATE;
    }
    // SQLite's default Windows VFS refuses paths over 1,040 bytes; this one is the same with a
    // 32,767-character limit, so a deep project folder works.
    #[cfg(windows)]
    let mut conn = Connection::open_with_flags_and_vfs(file, flags, "win32-longpath")?;
    #[cfg(not(windows))]
    let mut conn = Connection::open_with_flags(file, flags)?;
    conn.busy_handler(Some(wait_for_lock()))?;
    // First, before SQLite reads the file's schema.
    conn.pragma_update(None, "trusted_schema", false)?;
    conn.pragma_update(None, "synchronous", "FULL")?;
    conn.pragma_update(None, "journal_mode", "DELETE")?;
    Ok(conn)
}

/// The busy handler for one connection, and so for one use of the store: it waits
/// [`BUSY_TIMEOUT`] of real time in all, over every lock the use waits for (the schema read,
/// `BEGIN IMMEDIATE`, the commit). SQLite's own busy timeout counts only the sleeps it asks for,
/// which last longer on Windows, as do its lock retries: there a 2 s busy timeout took 3.2 s for
/// one lock.
fn wait_for_lock() -> impl FnMut(i32) -> bool + Send + 'static {
    let mut left = BUSY_TIMEOUT;
    let mut previous = Instant::now();
    move |earlier_calls| {
        let now = Instant::now();
        // SQLite counts the calls for each lock from 0. Between two calls for the same lock the
        // call slept and SQLite tried again: all of it was waiting.
        if earlier_calls > 0 {
            left = left.saturating_sub(now.duration_since(previous));
        }
        previous = now;
        if left.is_zero() {
            return false;
        }
        std::thread::sleep(BUSY_RETRY.min(left));
        true
    }
}

/// The whole of `sqlite_schema`, as [`SCHEMA_TEXT`] writes it; `None` for an empty file.
fn schema_text(conn: &Connection) -> Result<Option<String>, rusqlite::Error> {
    conn.query_row(SCHEMA_TEXT, [], |row| row.get(0))
}

/// [`schema_text`] of a file made from `schema.sql`.
fn expected_schema() -> &'static str {
    static EXPECTED: OnceLock<String> = OnceLock::new();
    EXPECTED.get_or_init(|| {
        let conn = Connection::open_in_memory().expect("an in-memory database opens");
        conn.execute_batch(SCHEMA).expect("schema.sql runs");
        schema_text(&conn)
            .expect("the schema reads back")
            .expect("schema.sql makes tables")
    })
}

/// The `kind` and `resource` a resource is looked up by: a file's path folded with
/// [`fold_file`], any other ID as it is.
fn resource_key(resource: &ResourceRef) -> (&str, String) {
    let kind = resource.kind.as_str();
    let id = resource.id.as_str();
    if kind == "file" {
        (kind, fold_file(id))
    } else {
        (kind, id.to_string())
    }
}

/// Inserts `mark` for every unmarked record that tested what `touched` names.
fn mark_touched(tx: &Transaction<'_>, touched: &Tested, mark: &str) -> Result<(), StoreError> {
    let (kind, resource) = resource_key(&touched.resource);
    tx.execute(
        "INSERT INTO stale (evidence, mark) SELECT DISTINCT t.evidence, ?1 FROM tested t \
         WHERE t.kind = ?2 AND t.resource = ?3 \
         AND NOT EXISTS (SELECT 1 FROM stale s WHERE s.evidence = t.evidence)",
        params![mark, kind, resource],
    )?;
    if let (Some(studio_id), Some(path)) = (&touched.studio_id, &touched.path) {
        tx.execute(
            "INSERT INTO stale (evidence, mark) SELECT DISTINCT t.evidence, ?1 FROM tested t \
             WHERE t.studio_id = ?2 AND t.path = ?3 \
             AND NOT EXISTS (SELECT 1 FROM stale s WHERE s.evidence = t.evidence)",
            params![mark, studio_id, path.to_ascii_lowercase()],
        )?;
    }
    Ok(())
}

/// Inserts `record` and one `tested` row for each thing it tested.
fn insert(tx: &Transaction<'_>, record: &EvidenceRecord) -> Result<(), StoreError> {
    let json = serde_json::to_string(record)
        .map_err(|err| StoreError::Io(format!("a record couldn't be written: {err}")))?;
    tx.execute(
        "INSERT INTO evidence (id, result, record) VALUES (?1, ?2, ?3)",
        params![record.id.as_str(), word(record.result)?, json],
    )?;
    let seq = tx.last_insert_rowid();
    let mut statement = tx.prepare(
        "INSERT INTO tested (evidence, kind, resource, studio_id, path) \
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for tested in &record.tested {
        let (kind, resource) = resource_key(&tested.resource);
        // A lookup key only: the record keeps the path as it was written.
        let path = tested.path.as_deref().map(str::to_ascii_lowercase);
        statement.execute(params![seq, kind, resource, tested.studio_id, path])?;
    }
    Ok(())
}

/// The result's word, as the record's JSON spells it.
fn word(result: EvidenceResult) -> Result<String, StoreError> {
    match serde_json::to_value(result) {
        Ok(Value::String(word)) => Ok(word),
        _ => Err(StoreError::Io("a result couldn't be written".to_string())),
    }
}

fn mark_json(mark: &StaleMark) -> Result<String, StoreError> {
    serde_json::to_string(mark)
        .map_err(|err| StoreError::Io(format!("a stale mark couldn't be written: {err}")))
}

/// A record and its mark, read back.
fn stored(record: &str, mark: Option<&str>) -> Result<Stored, StoreError> {
    let record = serde_json::from_str(record).map_err(|err| unreadable("record", &err))?;
    let stale = mark
        .map(serde_json::from_str)
        .transpose()
        .map_err(|err| unreadable("stale mark", &err))?;
    Ok(Stored { record, stale })
}

/// A stored value that doesn't parse. Says where, not what: the text could be anything.
fn unreadable(what: &str, err: &serde_json::Error) -> StoreError {
    StoreError::Damaged(format!(
        "a stored {what} can't be read, at line {} column {}",
        err.line(),
        err.column()
    ))
}

/// An OS error, in words. `io::Error`'s text never holds the path.
fn io_error(action: &str, err: &io::Error) -> StoreError {
    StoreError::Io(format!("couldn't {action}: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::collections::HashSet;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    use betterstudio_protocol::{
        Change, ChangeKind, ChangeState, EVIDENCE_FORMAT_VERSION, EvidenceCheck,
        EvidenceEnvironment, EvidenceKind, OperationName, OperationVersion, ResourceId,
        ResourceKind, ResourceRef, Revision, StaleReason,
    };
    use rusqlite::Connection;
    use serde_json::json;
    use tempfile::TempDir;

    const AT: &str = "2026-12-20T10:00:00.000Z";

    fn project(id: &str) -> ProjectId {
        ProjectId::parse(id).unwrap()
    }

    /// A project folder with an empty `.betterstudio` in a temporary folder.
    struct Fixture {
        dir: TempDir,
    }

    impl Fixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            fs::create_dir(dir.path().join(".betterstudio")).unwrap();
            Self { dir }
        }

        fn config(&self) -> PathBuf {
            self.dir.path().join(".betterstudio")
        }

        fn file(&self) -> PathBuf {
            self.config().join(EVIDENCE_FILE)
        }

        fn store(&self) -> EvidenceStore {
            EvidenceStore::at(&self.config(), &project("proj-a"))
        }
    }

    fn operation(name: &str) -> Operation {
        Operation {
            name: OperationName::parse(name).unwrap(),
            version: OperationVersion::new(1).unwrap(),
        }
    }

    fn resource(kind: &str, id: &str) -> ResourceRef {
        ResourceRef {
            kind: ResourceKind::parse(kind).unwrap(),
            id: ResourceId::parse(id).unwrap(),
        }
    }

    /// A file as a record tests it.
    fn file(path: &str) -> Tested {
        Tested {
            resource: resource("file", path),
            revision: Some(Revision::parse("file:sha256:0011").unwrap()),
            studio_id: None,
            path: Some(path.to_string()),
        }
    }

    /// An instance in Studio window `studio_id`, at `path`.
    fn instance(id: &str, studio_id: &str, path: &str) -> Tested {
        Tested {
            resource: resource("studio_instance", id),
            revision: Some(Revision::parse("studio:run-1:4").unwrap()),
            studio_id: Some(studio_id.to_string()),
            path: Some(path.to_string()),
        }
    }

    fn new_id() -> EvidenceId {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        EvidenceId::parse(format!("ev-{:032x}", NEXT.fetch_add(1, Ordering::Relaxed))).unwrap()
    }

    fn record_of(tested: Vec<Tested>, result: EvidenceResult) -> EvidenceRecord {
        EvidenceRecord {
            format_version: EVIDENCE_FORMAT_VERSION,
            id: new_id(),
            recorded_at: AT.to_string(),
            kind: EvidenceKind::Readback,
            result,
            operation: operation("sync.write_script"),
            change: Some(Change {
                resource: tested[0].resource.clone(),
                kind: ChangeKind::Modified,
                state: ChangeState::Synced,
                evidence_ids: Vec::new(),
            }),
            tested,
            checks: vec![EvidenceCheck {
                name: "studio_text".to_string(),
                result,
                expected: Some(json!({ "revision": "file:sha256:0011" })),
                measured: Some(json!({ "revision": "studio:sha256:0011", "bytes": 12 })),
                note: Some("checked once".to_string()),
            }],
            environment: EvidenceEnvironment {
                daemon_run: "run-1".to_string(),
                betterstudio_version: "0.0.0".to_string(),
                os: "windows".to_string(),
            },
        }
    }

    fn pass(tested: Vec<Tested>) -> EvidenceRecord {
        record_of(tested, EvidenceResult::Pass)
    }

    /// A batch that saves `records` and touches `touched`, all certain.
    fn batch(touched: Vec<Tested>, records: Vec<EvidenceRecord>) -> Batch {
        Batch {
            operation: operation("sync.write_script"),
            at: AT.to_string(),
            touched: touched
                .into_iter()
                .map(|tested| Touched {
                    tested,
                    certain: true,
                })
                .collect(),
            records,
            finished: None,
        }
    }

    fn all() -> Filter {
        Filter {
            file: None,
            result: None,
            limit: 1000,
        }
    }

    fn stale_reason(store: &EvidenceStore, id: &EvidenceId) -> Option<StaleReason> {
        store
            .get(id)
            .unwrap()
            .unwrap()
            .stale
            .map(|mark| mark.reason)
    }

    fn mark(reason: StaleReason, at: &str) -> StaleMark {
        StaleMark {
            reason,
            at: at.to_string(),
            operation: None,
        }
    }

    /// Calls every store method that opens the file and checks each refuses with `expected`.
    fn every_call_refuses(store: &EvidenceStore, expected: &StoreError) {
        let one = pass(vec![file("src/a.luau")]);
        assert_eq!(
            store
                .record(&batch(vec![file("src/a.luau")], vec![one.clone()]))
                .as_ref(),
            Err(expected),
            "record"
        );
        assert_eq!(store.get(&one.id).as_ref(), Err(expected), "get");
        assert_eq!(store.list(&all()).as_ref(), Err(expected), "list");
        assert_eq!(
            store
                .mark_stale(&one.id, &mark(StaleReason::Gone, AT))
                .as_ref(),
            Err(expected),
            "mark_stale"
        );
        // Its text names the file relative to the project, never by its full path.
        let text = expected.to_string();
        assert!(text.contains(".betterstudio/evidence.db"), "{text}");
        let folder = store.config_dir.parent().unwrap().to_string_lossy();
        assert!(!text.contains(&*folder), "{text}");
    }

    #[test]
    fn an_error_never_shows_the_full_path() {
        // rusqlite's message when a file can't be opened, and a path SQLite can't take.
        let cant_open = rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(14),
            Some(r"unable to open database file: \\?\C:\Users\Someone\game\.betterstudio\evidence.db".to_string()),
        );
        let invalid = rusqlite::Error::InvalidPath(PathBuf::from(r"C:\Users\Someone\game"));
        for err in [cant_open, invalid] {
            let text = StoreError::from(err).to_string();
            assert!(
                text.starts_with(".betterstudio/evidence.db couldn't be used: "),
                "{text}"
            );
            assert!(!text.contains("Someone"), "{text}");
        }
    }

    #[test]
    fn a_record_comes_back_as_it_was_saved() {
        let f = Fixture::new();
        let store = f.store();
        let mut saved = pass(vec![
            file("src/door.server.luau"),
            instance(
                "studio-1:path=ServerScriptService.Door",
                "studio-1",
                "ServerScriptService.Door",
            ),
        ]);
        saved.checks.push(EvidenceCheck {
            name: "integration".to_string(),
            result: EvidenceResult::Pass,
            expected: None,
            measured: None,
            note: None,
        });
        store.record(&batch(vec![], vec![saved.clone()])).unwrap();

        assert_eq!(
            store.get(&saved.id).unwrap(),
            Some(Stored {
                record: saved.clone(),
                stale: None
            })
        );
        let page = store.list(&all()).unwrap();
        assert_eq!(page.total, 1);
        assert_eq!(page.entries[0].record, saved);
        assert_eq!(store.get(&new_id()).unwrap(), None, "an ID it doesn't hold");
    }

    #[test]
    fn list_is_newest_first_and_filters() {
        let f = Fixture::new();
        let store = f.store();
        let a = pass(vec![file("src/a.luau")]);
        let b = record_of(vec![file("src/b.luau")], EvidenceResult::Inconclusive);
        let c = pass(vec![file("src/b.luau")]);
        for record in [&a, &b, &c] {
            store.record(&batch(vec![], vec![record.clone()])).unwrap();
        }
        let ids = |page: Page| -> Vec<EvidenceId> {
            page.entries.into_iter().map(|s| s.record.id).collect()
        };

        assert_eq!(
            ids(store.list(&all()).unwrap()),
            [&c.id, &b.id, &a.id].map(Clone::clone)
        );
        let two = store.list(&Filter { limit: 2, ..all() }).unwrap();
        assert_eq!(two.total, 3, "total counts every match, not just the page");
        assert_eq!(ids(two), [c.id.clone(), b.id.clone()]);
        let by_file = Filter {
            file: Some("src/b.luau".to_string()),
            ..all()
        };
        assert_eq!(
            ids(store.list(&by_file).unwrap()),
            [c.id.clone(), b.id.clone()]
        );
        let by_result = Filter {
            result: Some(EvidenceResult::Inconclusive),
            ..by_file
        };
        let page = store.list(&by_result).unwrap();
        assert_eq!(page.total, 1);
        assert_eq!(ids(page), std::slice::from_ref(&b.id));
    }

    #[test]
    fn updates_and_deletes_are_refused() {
        let f = Fixture::new();
        let store = f.store();
        let one = pass(vec![file("src/a.luau")]);
        store.record(&batch(vec![], vec![one.clone()])).unwrap();
        store
            .mark_stale(&one.id, &mark(StaleReason::ChangedOutside, AT))
            .unwrap();

        let raw = Connection::open(f.file()).unwrap();
        for sql in [
            "UPDATE evidence SET result = 'fail'",
            "DELETE FROM evidence",
            "UPDATE tested SET resource = 'src/b.luau'",
            "DELETE FROM tested",
            "UPDATE stale SET mark = '{}'",
            "DELETE FROM stale",
            "UPDATE project SET id = 'proj-b'",
            "DELETE FROM project",
        ] {
            let err = raw.execute(sql, []).unwrap_err();
            assert!(err.to_string().contains("append-only"), "{sql}: {err}");
        }
        drop(raw);
        assert_eq!(
            stale_reason(&store, &one.id),
            Some(StaleReason::ChangedOutside)
        );
        assert_eq!(store.list(&all()).unwrap().total, 1);
    }

    #[test]
    fn a_change_marks_older_evidence_and_not_its_own() {
        let f = Fixture::new();
        let store = f.store();
        let first = pass(vec![file("src/a.luau")]);
        store.record(&batch(vec![], vec![first.clone()])).unwrap();

        let second = pass(vec![file("src/a.luau")]);
        let mut change = batch(vec![file("src/a.luau")], vec![second.clone()]);
        change.operation = operation("sync.write_script");
        change.at = "2026-12-20T11:00:00.000Z".to_string();
        store.record(&change).unwrap();

        let marked = store.get(&first.id).unwrap().unwrap().stale.unwrap();
        assert_eq!(
            marked,
            StaleMark {
                reason: StaleReason::ChangedByOperation,
                at: "2026-12-20T11:00:00.000Z".to_string(),
                operation: Some(operation("sync.write_script")),
            }
        );
        assert_eq!(stale_reason(&store, &second.id), None, "its own record");

        // An unknown outcome marks it as may have changed.
        let mut unsure = batch(vec![], vec![]);
        unsure.touched.push(Touched {
            tested: file("src/a.luau"),
            certain: false,
        });
        store.record(&unsure).unwrap();
        assert_eq!(
            stale_reason(&store, &second.id),
            Some(StaleReason::MayHaveChanged)
        );
    }

    #[test]
    fn evidence_about_something_else_is_untouched() {
        let f = Fixture::new();
        let store = f.store();
        let a = pass(vec![file("src/a.luau")]);
        let b = pass(vec![file("src/b.luau")]);
        let door = pass(vec![instance(
            "studio:run-1:1",
            "studio-1",
            "Workspace.Door",
        )]);
        store
            .record(&batch(vec![], vec![a.clone(), b.clone(), door.clone()]))
            .unwrap();

        store
            .record(&batch(vec![file("src/b.luau")], vec![]))
            .unwrap();
        // Another instance, the same path in another Studio window, and a file named like the
        // instance's ID.
        store
            .record(&batch(
                vec![
                    instance("studio:run-1:2", "studio-1", "Workspace.Window"),
                    instance("studio:run-2:1", "studio-2", "Workspace.Door"),
                    file("studio:run-1:1"),
                ],
                vec![],
            ))
            .unwrap();

        assert_eq!(stale_reason(&store, &a.id), None);
        assert_eq!(
            stale_reason(&store, &b.id),
            Some(StaleReason::ChangedByOperation)
        );
        assert_eq!(stale_reason(&store, &door.id), None);
    }

    #[test]
    fn the_same_studio_path_marks_a_scripts_evidence() {
        let f = Fixture::new();
        let store = f.store();
        let script = pass(vec![
            file("src/door.server.luau"),
            instance(
                "studio-1:path=ServerScriptService.Door",
                "studio-1",
                "ServerScriptService.Door",
            ),
        ]);
        store.record(&batch(vec![], vec![script.clone()])).unwrap();

        // `studio.set_properties` disables the script, by its instance ID.
        store
            .record(&batch(
                vec![instance(
                    "studio:run-1:7",
                    "studio-1",
                    "serverscriptservice.door",
                )],
                vec![],
            ))
            .unwrap();
        assert_eq!(
            stale_reason(&store, &script.id),
            Some(StaleReason::ChangedByOperation)
        );
    }

    #[test]
    fn a_file_is_matched_as_this_os_compares_paths() {
        let folds = cfg!(any(windows, target_os = "macos"));
        assert_eq!(
            fold_file("Src/Ä.luau"),
            if folds { "src/ä.luau" } else { "Src/Ä.luau" }
        );
        assert_eq!(fold_file("src/a.luau"), "src/a.luau");

        let f = Fixture::new();
        let store = f.store();
        let one = pass(vec![file("src/A.luau")]);
        store.record(&batch(vec![], vec![one.clone()])).unwrap();
        store
            .record(&batch(vec![file("SRC/a.luau")], vec![]))
            .unwrap();
        assert_eq!(
            stale_reason(&store, &one.id).is_some(),
            folds,
            "src/A.luau touched as SRC/a.luau"
        );
        let by_file = Filter {
            file: Some("src/a.LUAU".to_string()),
            ..all()
        };
        assert_eq!(store.list(&by_file).unwrap().total, u64::from(folds));
    }

    #[test]
    fn the_first_mark_is_kept() {
        let f = Fixture::new();
        let store = f.store();
        let one = pass(vec![file("src/a.luau")]);
        store.record(&batch(vec![], vec![one.clone()])).unwrap();

        let first = mark(StaleReason::ChangedOutside, "2026-12-20T10:05:00.000Z");
        store.mark_stale(&one.id, &first).unwrap();
        store
            .record(&batch(vec![file("src/a.luau")], vec![]))
            .unwrap();
        store
            .mark_stale(
                &one.id,
                &mark(StaleReason::Gone, "2026-12-20T10:10:00.000Z"),
            )
            .unwrap();
        assert_eq!(store.get(&one.id).unwrap().unwrap().stale, Some(first));

        // An ID it doesn't hold: nothing to mark.
        store
            .mark_stale(&new_id(), &mark(StaleReason::Gone, AT))
            .unwrap();
        assert_eq!(store.list(&all()).unwrap().total, 1);
    }

    #[test]
    fn a_finished_note_is_deleted_with_the_records() {
        let f = Fixture::new();
        let store = f.store();
        store.record(&batch(vec![], vec![])).unwrap();
        let raw = Connection::open(f.file()).unwrap();
        raw.execute(
            "INSERT INTO running (daemon_run, note) VALUES ('run-1', '{}')",
            [],
        )
        .unwrap();
        let note = raw.last_insert_rowid();
        drop(raw);

        let mut done = batch(vec![], vec![pass(vec![file("src/a.luau")])]);
        done.finished = Some(note);
        store.record(&done).unwrap();
        let raw = Connection::open(f.file()).unwrap();
        let left: i64 = raw
            .query_row("SELECT count(*) FROM running", [], |row| row.get(0))
            .unwrap();
        assert_eq!(left, 0);
    }

    #[test]
    fn reading_never_creates_the_file() {
        let f = Fixture::new();
        let store = f.store();
        let id = new_id();
        assert_eq!(store.get(&id).unwrap(), None);
        assert_eq!(
            store.list(&all()).unwrap(),
            Page {
                entries: Vec::new(),
                total: 0
            }
        );
        store.mark_stale(&id, &mark(StaleReason::Gone, AT)).unwrap();
        assert!(
            fs::symlink_metadata(f.file()).is_err(),
            "evidence.db exists"
        );

        // No .betterstudio folder at all: nothing is created either.
        let bare = tempfile::tempdir().unwrap();
        let config = bare.path().join(".betterstudio");
        let store = EvidenceStore::at(&config, &project("proj-a"));
        assert_eq!(store.get(&id).unwrap(), None);
        assert_eq!(store.list(&all()).unwrap().total, 0);
        assert!(
            fs::symlink_metadata(&config).is_err(),
            ".betterstudio exists"
        );
    }

    #[test]
    fn another_projects_file_is_refused() {
        let f = Fixture::new();
        f.store()
            .record(&batch(vec![], vec![pass(vec![file("src/a.luau")])]))
            .unwrap();
        let before = fs::read(f.file()).unwrap();

        let other = EvidenceStore::at(&f.config(), &project("proj-b"));
        every_call_refuses(&other, &StoreError::WrongProject);
        assert_eq!(fs::read(f.file()).unwrap(), before);
    }

    #[test]
    fn a_damaged_or_planted_file_is_refused_and_left_alone() {
        let good = Fixture::new();
        good.store()
            .record(&batch(vec![], vec![pass(vec![file("src/a.luau")])]))
            .unwrap();
        let ours = fs::read(good.file()).unwrap();

        let cut = ours[..100].to_vec();
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        let random: Vec<u8> = (0..8192)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                seed as u8
            })
            .collect();
        let with_trigger = {
            let f = Fixture::new();
            fs::write(f.file(), &ours).unwrap();
            let raw = Connection::open(f.file()).unwrap();
            raw.execute_batch(
                "CREATE TRIGGER planted AFTER INSERT ON evidence BEGIN SELECT 1; END;",
            )
            .unwrap();
            drop(raw);
            fs::read(f.file()).unwrap()
        };

        for (name, bytes) in [
            ("cut to 100 bytes", cut),
            ("random bytes", random),
            ("an extra trigger", with_trigger),
        ] {
            let f = Fixture::new();
            fs::write(f.file(), &bytes).unwrap();
            let store = f.store();
            for result in [
                store
                    .record(&batch(vec![], vec![pass(vec![file("src/a.luau")])]))
                    .err(),
                store.get(&new_id()).err(),
                store.list(&all()).err(),
                store
                    .mark_stale(&new_id(), &mark(StaleReason::Gone, AT))
                    .err(),
            ] {
                assert!(
                    matches!(result, Some(StoreError::Damaged(_))),
                    "{name}: {result:?}"
                );
            }
            assert_eq!(fs::read(f.file()).unwrap(), bytes, "{name}: bytes changed");
        }
    }

    #[test]
    fn a_newer_format_is_refused() {
        let f = Fixture::new();
        f.store()
            .record(&batch(vec![], vec![pass(vec![file("src/a.luau")])]))
            .unwrap();
        let raw = Connection::open(f.file()).unwrap();
        raw.pragma_update(None, "user_version", 2).unwrap();
        drop(raw);
        let before = fs::read(f.file()).unwrap();

        every_call_refuses(&f.store(), &StoreError::NewerFormat(2));
        assert_eq!(fs::read(f.file()).unwrap(), before);
    }

    #[test]
    fn a_held_lock_is_busy_within_three_seconds() {
        let f = Fixture::new();
        let store = f.store();
        store
            .record(&batch(vec![], vec![pass(vec![file("src/a.luau")])]))
            .unwrap();

        let holder = Connection::open(f.file()).unwrap();
        holder.execute_batch("BEGIN EXCLUSIVE").unwrap();
        let busy_in_time = |name: &str, call: &dyn Fn() -> Result<(), StoreError>| {
            let started = Instant::now();
            assert_eq!(call(), Err(StoreError::Busy), "{name}");
            let waited = started.elapsed();
            assert!(
                waited >= Duration::from_secs(1) && waited < Duration::from_secs(3),
                "{name} waited {waited:?}"
            );
        };
        busy_in_time("record", &|| {
            store.record(&batch(vec![], vec![pass(vec![file("src/b.luau")])]))
        });
        busy_in_time("list", &|| store.list(&all()).map(|_| ()));
        holder.execute_batch("ROLLBACK").unwrap();
        drop(holder);
        store
            .record(&batch(vec![], vec![pass(vec![file("src/b.luau")])]))
            .unwrap();
        assert_eq!(store.list(&all()).unwrap().total, 2);
    }

    #[test]
    fn two_threads_lose_nothing() {
        let f = Fixture::new();
        let store = f.store();
        let made: Vec<EvidenceId> = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..2)
                .map(|_| {
                    scope.spawn(|| {
                        (0..100)
                            .map(|_| {
                                let one = pass(vec![file("src/a.luau")]);
                                store.record(&batch(vec![], vec![one.clone()])).unwrap();
                                one.id
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            workers
                .into_iter()
                .flat_map(|worker| worker.join().unwrap())
                .collect()
        });

        let page = store.list(&all()).unwrap();
        assert_eq!(page.total, 200);
        let listed: HashSet<EvidenceId> = page.entries.into_iter().map(|s| s.record.id).collect();
        assert_eq!(listed.len(), 200, "IDs are unique");
        assert_eq!(listed, made.into_iter().collect::<HashSet<_>>());
    }

    /// Makes `link` point at the folder `target`: a junction on Windows, where a symbolic link
    /// needs a privilege, and a symbolic link elsewhere.
    fn link_folder(target: &Path, link: &Path) {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let status = std::process::Command::new("cmd")
                .raw_arg(format!(
                    "/c mklink /J \"{}\" \"{}\" >nul",
                    link.display(),
                    target.display()
                ))
                .status()
                .unwrap();
            assert!(status.success(), "mklink /J failed");
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
    }

    /// Makes `link` a symbolic link to the file `target`. On Windows that needs a privilege (or
    /// developer mode), so `false` means it couldn't be made there.
    #[cfg(windows)]
    fn link_file(target: &Path, link: &Path) -> bool {
        std::os::windows::fs::symlink_file(target, link).is_ok()
    }

    #[cfg(unix)]
    fn link_file(target: &Path, link: &Path) -> bool {
        std::os::unix::fs::symlink(target, link).unwrap();
        true
    }

    #[test]
    fn a_link_is_not_followed() {
        // The real files, with a good evidence.db of project proj-a.
        let real = Fixture::new();
        real.store()
            .record(&batch(vec![], vec![pass(vec![file("src/a.luau")])]))
            .unwrap();
        let before = fs::read(real.file()).unwrap();

        // .betterstudio is a link to that folder.
        let linked = tempfile::tempdir().unwrap();
        let config = linked.path().join(".betterstudio");
        link_folder(&real.config(), &config);
        let store = EvidenceStore::at(&config, &project("proj-a"));
        every_call_refuses(&store, &StoreError::UnsafeFolder);
        assert_eq!(fs::read(real.file()).unwrap(), before);

        // evidence.db is a link to that file. On Windows this runs only where file links can
        // be made without a privilege.
        let f = Fixture::new();
        if link_file(&real.file(), &f.file()) {
            every_call_refuses(&f.store(), &StoreError::UnsafeFolder);
            assert_eq!(fs::read(real.file()).unwrap(), before);
        }

        // evidence.db is a folder.
        let f = Fixture::new();
        fs::create_dir(f.file()).unwrap();
        every_call_refuses(&f.store(), &StoreError::UnsafeFolder);
        assert_eq!(fs::read_dir(f.file()).unwrap().count(), 0);
    }

    #[test]
    fn a_journal_that_is_a_link_is_refused() {
        // SQLite rolls a hot journal back into the file on its first read, before any check of
        // ours runs, so a planted journal could write through a link.
        let f = Fixture::new();
        f.store()
            .record(&batch(vec![], vec![pass(vec![file("src/a.luau")])]))
            .unwrap();
        let before = fs::read(f.file()).unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        fs::write(elsewhere.path().join("kept.txt"), b"kept").unwrap();
        let journal = f.config().join(format!("{EVIDENCE_FILE}-journal"));
        link_folder(elsewhere.path(), &journal);

        every_call_refuses(&f.store(), &StoreError::UnsafeFolder);
        assert_eq!(fs::read(f.file()).unwrap(), before);
        let left: Vec<_> = fs::read_dir(elsewhere.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(left, ["kept.txt"]);
        assert!(
            fs::symlink_metadata(&journal)
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }

    #[test]
    fn a_long_folder_with_spaces_and_accents_works() {
        let dir = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(dir.path()).unwrap();
        let mut nested = PathBuf::new();
        // Past 260 characters, and past the 1,040 bytes SQLite's default Windows VFS takes.
        while base.join(&nested).as_os_str().len() < 1100 {
            nested.push("Tést Földer ünïcödé 0123456789");
        }
        let config = dir.path().join(nested).join(".betterstudio");
        fs::create_dir_all(&config).unwrap();
        let canonical = fs::canonicalize(&config).unwrap();
        let text = canonical.to_str().unwrap();
        assert!(
            text.chars().count() > 300,
            "{} characters",
            text.chars().count()
        );
        assert!(text.contains("Tést Földer"));

        let store = EvidenceStore::at(&config, &project("proj-a"));
        let one = pass(vec![file("src/a.luau")]);
        store.record(&batch(vec![], vec![one.clone()])).unwrap();
        assert_eq!(store.get(&one.id).unwrap().unwrap().record, one);
        assert!(
            fs::symlink_metadata(canonical.join(EVIDENCE_FILE))
                .unwrap()
                .is_file()
        );
    }
}
