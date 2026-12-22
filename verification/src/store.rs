//! The evidence store: `.betterstudio/evidence.db`, one append-only SQLite file per project
//! (decision 0012 rules 1, 8 and 9).
//!
//! - **Append-only:** triggers refuse every `UPDATE` and `DELETE` on `project`, `evidence`,
//!   `tested` and `stale` (`schema.sql`). Only `running` rows are ever deleted.
//! - **Opening:** each call opens its own connection and closes it, so nothing holds the project
//!   folder open on Windows. SQLite acts on some files on its first read, before any check of
//!   ours could run, and its no-follow flag (also set) does nothing on Windows, so before SQLite
//!   sees anything:
//!   - `.betterstudio` must be a real folder, `evidence.db` and its rollback journal
//!     `evidence.db-journal`, where they exist, regular files, and `evidence.db-wal` and
//!     `evidence.db-shm` no link. A link, a junction or a folder is refused on every OS.
//!   - A non-empty file's header must be SQLite's, in rollback-journal mode, with our
//!     `application_id` and `user_version` (checked first, so a newer format says so).
//!   - A journal may not name a super-journal, a path SQLite would read and maybe delete.
//!   - Nothing may be at `evidence.db-wal` or `evidence.db-shm`: the store never uses a
//!     write-ahead log, and SQLite would open both and replay the log.
//!
//!   Then `trusted_schema=OFF`, `cell_size_check=ON`, `synchronous=FULL` and
//!   `journal_mode=DELETE`, and each use waits at most 2 s in all for its turn and for other
//!   connections' locks. Uses of one file in this process take turns: the header check opens and
//!   closes the file, which on macOS and Linux would drop the locks of another use beside it.
//! - **Checking:** before anything else runs, an existing file's `application_id`,
//!   `user_version`, whole schema and project ID must be ours; otherwise the call fails.
//!   BetterStudio never repairs, moves or deletes the file, and a refused file stays as it was,
//!   with one exception: a regular hot journal beside it, as a crash leaves one (or as someone
//!   plants one), is rolled back into it by SQLite when it first reads the file, before that
//!   check. That is SQLite's crash recovery, and it runs for every file.
//! - **Marking:** one `IMMEDIATE` transaction marks older evidence stale first and saves the new
//!   records second, so a change never marks its own evidence (rule 9).
//! - **Running notes:** a change about to run leaves a note in `running` ([`RunningNote`]),
//!   deleted with its records or once it ended without changing anything. Another daemon run's
//!   note is a change whose outcome was never saved ([`EvidenceStore::cut_off`]): the daemon
//!   saves a record in its place, once ([`EvidenceStore::record_cut_off`], rule 12).
//! - **Reading:** a record this build can't read (another format, one that breaks a rule every
//!   saved record keeps, or a damaged one) is counted and left out, so it hides no other; asked
//!   for by its ID it is [`StoreError::Unreadable`]. It can still be marked stale. The file travels
//!   with the project folder, so what a record says is data: a forged row can't be told from a real
//!   one (rule 16).
//!
//! Errors name `.betterstudio/evidence.db`, never an absolute path.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use betterstudio_protocol::{
    ChangeState, EVIDENCE_FORMAT_VERSION, EvidenceId, EvidenceRecord, EvidenceResult, Operation,
    ProjectId, ResourceRef, StaleMark, StaleReason, Tested,
};
use rusqlite::{
    Connection, ErrorCode, OpenFlags, OptionalExtension, Row, Transaction, TransactionBehavior,
    params,
};
use serde_json::Value;

/// The store's file name inside `.betterstudio`.
pub const EVIDENCE_FILE: &str = "evidence.db";
/// SQLite's rollback journal for [`EVIDENCE_FILE`], beside it.
const JOURNAL_FILE: &str = "evidence.db-journal";
/// SQLite's write-ahead log and its shared memory, which the store never uses.
const WAL_FILE: &str = "evidence.db-wal";
const SHM_FILE: &str = "evidence.db-shm";
/// The first 16 bytes of every SQLite database.
const HEADER_MAGIC: &[u8; 16] = b"SQLite format 3\0";
/// The last 8 bytes of a rollback journal that names a super-journal (and its first 8).
const JOURNAL_MAGIC: [u8; 8] = [0xd9, 0xd5, 0x05, 0xf9, 0x20, 0xa1, 0x63, 0xd7];
/// How errors name the file: relative to the project folder, never an absolute path.
const SHOWN: &str = ".betterstudio/evidence.db";
/// `PRAGMA application_id`: "BSEV".
const APPLICATION_ID: i64 = 0x4253_4556;
/// `PRAGMA user_version`: the file format this build writes and reads.
const FORMAT: i64 = 1;
/// The tables, indexes and triggers of format [`FORMAT`].
const SCHEMA: &str = include_str!("schema.sql");
/// How long one use of the store waits for its turn and for other connections' locks, in all and in
/// real time, before it gives up with [`StoreError::Busy`] (the busy timeout).
const BUSY_TIMEOUT: Duration = Duration::from_secs(2);
/// Who uses each evidence file in this process, by ticket, and who waits for it, in order: the
/// first has its turn. And the signal that a turn ended. See [`Turn`].
static QUEUES: Mutex<BTreeMap<PathBuf, VecDeque<u64>>> = Mutex::new(BTreeMap::new());
static TURN_ENDED: Condvar = Condvar::new();
static NEXT_TICKET: AtomicU64 = AtomicU64::new(0);
/// How often a waiting call tries the lock again.
const BUSY_RETRY: Duration = Duration::from_millis(10);
/// The most notes one [`EvidenceStore::cut_off`] gives, so a file full of them isn't loaded whole
/// each time. Turning them into records takes as many calls as its time allows (decision 0012 rule
/// 12), so this sets no limit of its own.
pub const CUT_OFF_PAGE: usize = 100;
/// The whole of `sqlite_schema` as one text: every column of every entry, quoted, so no two
/// schemas give the same text.
const SCHEMA_TEXT: &str = "SELECT group_concat(quote(type) || ' ' || quote(name) || ' ' || \
     quote(tbl_name) || ' ' || quote(sql), char(10) ORDER BY name) FROM sqlite_schema";
/// The records, as [`read_row`] reads them.
const RECORDS: &str = "FROM evidence e LEFT JOIN stale s ON s.evidence = e.seq";
/// Whether a [`Filter`] lets a record through, over `evidence e`: `?1` a result word, `?2` a folded
/// file path, each `NULL` for any.
const MATCHES: &str = "(?1 IS NULL OR e.result = ?1) AND (?2 IS NULL OR EXISTS \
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
    /// How many records match the filter, past the limit too. One this build can't read isn't
    /// counted: `unreadable` says how many of those there are.
    pub total: u64,
    /// How many of the project's records, whatever the filter, this build can't read (decision
    /// 0012 rule 8): their JSON isn't a record, they are in another format, they break a rule
    /// every saved record keeps, or they name another ID than the one they were saved under.
    pub unreadable: u64,
}

/// A change about to run (decision 0012 rule 12): saved before its handler starts and deleted
/// once its records are saved or it ended without changing anything. One left by another daemon
/// run is a change whose outcome was never saved. Never holds content or property values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningNote {
    /// The operation that runs the change.
    pub operation: Operation,
    /// When it started: RFC 3339, UTC.
    pub started_at: String,
    /// What it changes, when known: a project-relative file path, or a Studio dot path.
    pub path: Option<String>,
    /// The Studio window it runs in, when known.
    pub studio_id: Option<String>,
}

/// What [`EvidenceStore::cut_off`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CutOff {
    /// The notes, oldest first, each with its ID.
    pub notes: Vec<(i64, RunningNote)>,
    /// How many more there are that can't be read, such as one something else wrote or damaged.
    /// Nothing says what they changed, and BetterStudio leaves them there. With `more`, only those
    /// among the notes read so far.
    pub unreadable: u64,
    /// Whether notes were left out: one call gives at most [`CUT_OFF_PAGE`], and the next call,
    /// once these are records, goes on after them.
    pub more: bool,
}

/// What [`EvidenceStore::unknown_outcomes`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unconfirmed {
    /// How many unmarked records of a change whose outcome is `unknown` were recorded since the
    /// time asked about.
    pub count: u64,
    /// The newest of their IDs, newest first, at most as many as asked for.
    pub newest: Vec<EvidenceId>,
    /// How many of the project's records this build can't read (as [`Page::unreadable`]). Any of
    /// them may be of an unknown change, so with any, `count` is incomplete.
    pub unreadable: u64,
}

/// Why the store couldn't be used. Its text names `.betterstudio/evidence.db`, never an absolute
/// path. BetterStudio never repairs, moves or deletes the file; it stays as it was, unless SQLite
/// rolled a regular hot journal beside it back into it first, as it does with every file it
/// reads (module docs).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    /// `.betterstudio` isn't a real folder, or `evidence.db` or a file SQLite keeps beside it
    /// (its journal, or a write-ahead log) is a link, a junction or the wrong kind of entry, so
    /// SQLite was never given the file.
    UnsafeFolder,
    /// The file belongs to another project.
    WrongProject,
    /// The file is damaged or isn't BetterStudio's, and why.
    Damaged(String),
    /// The file is in this newer format.
    NewerFormat(i64),
    /// This build can't read the one record asked for, and why. The file is otherwise usable.
    Unreadable(String),
    /// Something else held the file, in this process or another: the call waited 2 s in all.
    Busy,
    /// Anything else, such as a read-only or full disk, in words.
    Io(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::UnsafeFolder => write!(
                f,
                "{SHOWN} wasn't opened: .betterstudio, the file or a file beside it is a link or \
                 the wrong kind of entry"
            ),
            StoreError::WrongProject => write!(
                f,
                "{SHOWN} belongs to another project; delete it to start this project's own evidence"
            ),
            StoreError::Damaged(why) => write!(
                f,
                "{SHOWN} is damaged or isn't BetterStudio's ({why}); BetterStudio didn't repair, \
                 move or delete it"
            ),
            StoreError::NewerFormat(found) => write!(
                f,
                "{SHOWN} is in format {found}; this build reads format {FORMAT}"
            ),
            StoreError::Unreadable(why) => write!(
                f,
                "{SHOWN} holds this record in a form this version of BetterStudio can't read: {why}"
            ),
            StoreError::Busy => write!(
                f,
                "{SHOWN} is busy: something else was using it for the {} s this call waits",
                BUSY_TIMEOUT.as_secs()
            ),
            StoreError::Io(why) => write!(f, "{SHOWN} couldn't be used: {why}"),
        }
    }
}

impl std::error::Error for StoreError {}

/// A SQLite failure as a [`StoreError`]. Never uses rusqlite's message, which names the full
/// path when the file can't be opened: only SQLite's description of the code.
fn sqlite_error(err: rusqlite::Error) -> StoreError {
    // A stored value of a type our own schema never writes there, or text that isn't UTF-8,
    // which BetterStudio never writes: the file was changed by something else.
    if matches!(
        err,
        rusqlite::Error::InvalidColumnType(..)
            | rusqlite::Error::FromSqlConversionFailure(..)
            | rusqlite::Error::Utf8Error(..)
    ) {
        return StoreError::Damaged(
            "a stored value isn't of the type BetterStudio writes".to_string(),
        );
    }
    match err.sqlite_error_code() {
        Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => StoreError::Busy,
        Some(ErrorCode::DatabaseCorrupt) => {
            StoreError::Damaged("SQLite found it malformed".to_string())
        }
        Some(ErrorCode::NotADatabase) => {
            StoreError::Damaged("it isn't an SQLite database".to_string())
        }
        _ => StoreError::Io(match err {
            rusqlite::Error::SqliteFailure(code, _) => format!(
                "{} (SQLite error {})",
                rusqlite::ffi::code_to_str(code.extended_code.into()),
                code.extended_code
            ),
            rusqlite::Error::InvalidPath(_) => "its path can't be given to SQLite".to_string(),
            _ => "an SQLite call failed".to_string(),
        }),
    }
}

/// One use of an evidence file in this process. Uses of the same file take turns, because
/// [`check_header`] opens and closes it beside SQLite: on macOS and Linux, closing any descriptor
/// of a file drops every lock the process holds on it, so a check beside another use would drop
/// that use's SQLite locks, and another process could then write in the middle of it.
///
/// First come, first served: with several agents editing at once, a use that anyone could overtake
/// waited many times as long as those before it took, and on a slow disk ran out of time.
struct Turn {
    file: PathBuf,
    /// How long this use may still wait for SQLite's locks.
    left: Duration,
}

impl Turn {
    /// Waits for `file`'s turn, at most [`BUSY_TIMEOUT`]. What is left of that is for SQLite's
    /// locks.
    fn take(file: &Path) -> Result<Self, StoreError> {
        let started = Instant::now();
        let ticket = NEXT_TICKET.fetch_add(1, Ordering::Relaxed);
        let mut queues = QUEUES.lock().unwrap_or_else(PoisonError::into_inner);
        queues
            .entry(file.to_path_buf())
            .or_default()
            .push_back(ticket);
        let (mut queues, waited) = TURN_ENDED
            .wait_timeout_while(queues, BUSY_TIMEOUT, |queues| {
                queues[file].front() != Some(&ticket)
            })
            .unwrap_or_else(PoisonError::into_inner);
        if waited.timed_out() {
            // Someone else is first, so the queue stays and nobody's turn has come.
            if let Some(queue) = queues.get_mut(file) {
                queue.retain(|waiting| *waiting != ticket);
            }
            return Err(StoreError::Busy);
        }
        Ok(Self {
            file: file.to_path_buf(),
            left: BUSY_TIMEOUT.saturating_sub(started.elapsed()),
        })
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let mut queues = QUEUES.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(queue) = queues.get_mut(&self.file) {
            queue.pop_front();
            if queue.is_empty() {
                queues.remove(&self.file);
            }
        }
        TURN_ENDED.notify_all();
    }
}

/// An evidence file, open for one use.
struct Opened {
    /// Declared before `_turn`, so it is closed before the next use may start.
    conn: Connection,
    file: PathBuf,
    _turn: Turn,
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

    /// Saves one change's batch in one `IMMEDIATE` transaction: deletes its running note, marks
    /// every unmarked record the change touched, then inserts its records. Creates the file when
    /// it doesn't exist.
    pub fn record(&self, batch: &Batch) -> Result<(), StoreError> {
        let mut opened = self.open_or_create()?;
        let tx = opened
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(sqlite_error)?;
        if self.check(&tx, &opened.file)? == Found::Empty {
            self.create(&tx)?;
        }
        if let Some(note) = batch.finished {
            tx.execute("DELETE FROM running WHERE id = ?1", [note])
                .map_err(sqlite_error)?;
        }
        save(&tx, batch)?;
        tx.commit().map_err(sqlite_error)
    }

    /// Saves `batch` in place of its running note, `batch.finished`, only while that note is
    /// still there: deleting it and saving the batch are one `IMMEDIATE` transaction, so two uses
    /// that read the same note from [`EvidenceStore::cut_off`] save one record of it between
    /// them. `false`, with nothing saved, when the note was gone (or `batch` names none). Never
    /// creates the file.
    pub fn record_cut_off(&self, batch: &Batch) -> Result<bool, StoreError> {
        let Some(note) = batch.finished else {
            return Ok(false);
        };
        let Some(mut opened) = self.open_existing()? else {
            return Ok(false);
        };
        let tx = opened
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(sqlite_error)?;
        if self.check(&tx, &opened.file)? == Found::Empty {
            return Ok(false);
        }
        let deleted = tx
            .execute("DELETE FROM running WHERE id = ?1", [note])
            .map_err(sqlite_error)?;
        if deleted == 0 {
            return Ok(false);
        }
        save(&tx, batch)?;
        tx.commit().map_err(sqlite_error)?;
        Ok(true)
    }

    /// Saves a running note for a change of this daemon run, `daemon_run`, about to start, and
    /// returns its ID (decision 0012 rule 12). Creates the file when it doesn't exist.
    pub fn begin(&self, daemon_run: &str, note: &RunningNote) -> Result<i64, StoreError> {
        let mut opened = self.open_or_create()?;
        let tx = opened
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(sqlite_error)?;
        if self.check(&tx, &opened.file)? == Found::Empty {
            self.create(&tx)?;
        }
        tx.execute(
            "INSERT INTO running (daemon_run, note) VALUES (?1, ?2)",
            params![daemon_run, note_json(note)?],
        )
        .map_err(sqlite_error)?;
        let id = tx.last_insert_rowid();
        tx.commit().map_err(sqlite_error)?;
        Ok(id)
    }

    /// Deletes running note `id`: its change ended without changing anything. A note the store
    /// doesn't hold deletes nothing. Never creates the file.
    pub fn finish(&self, id: i64) -> Result<(), StoreError> {
        let Some(mut opened) = self.open_existing()? else {
            return Ok(());
        };
        let tx = opened
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(sqlite_error)?;
        if self.check(&tx, &opened.file)? == Found::Empty {
            return Ok(());
        }
        tx.execute("DELETE FROM running WHERE id = ?1", [id])
            .map_err(sqlite_error)?;
        tx.commit().map_err(sqlite_error)
    }

    /// The running notes other daemon runs than `daemon_run` left, oldest first, each with its ID:
    /// changes whose outcome was never saved, because that run stopped or couldn't save it. At most
    /// [`CUT_OFF_PAGE`] a call ([`CutOff::more`] says when there are more). A note that can't be
    /// read is counted and doesn't hide the others. Reads only, and never creates the file.
    pub fn cut_off(&self, daemon_run: &str) -> Result<CutOff, StoreError> {
        let mut found = CutOff::default();
        let Some(mut opened) = self.open_existing()? else {
            return Ok(found);
        };
        let tx = opened.conn.transaction().map_err(sqlite_error)?;
        if self.check(&tx, &opened.file)? == Found::Empty {
            return Ok(found);
        }
        let mut statement = tx
            .prepare("SELECT id, note FROM running WHERE daemon_run <> ?1 ORDER BY id")
            .map_err(sqlite_error)?;
        let rows = statement
            .query_map([daemon_run], |row| {
                // `None` for text that isn't UTF-8, too: that note alone is unreadable.
                let note = row.get_ref(1)?.as_str().ok().and_then(parse_note);
                Ok((row.get::<_, i64>(0)?, note))
            })
            .map_err(sqlite_error)?;
        for row in rows {
            let row = row.map_err(sqlite_error)?;
            // One row past a full page is enough to know there are more; SQLite reads no further.
            if found.notes.len() == CUT_OFF_PAGE {
                found.more = true;
                break;
            }
            match row {
                (id, Some(note)) => found.notes.push((id, note)),
                (_, None) => found.unreadable += 1,
            }
        }
        Ok(found)
    }

    /// The unmarked records recorded at or after `since` (RFC 3339, UTC) whose change's outcome
    /// is `unknown`: how many, and the newest `newest` of their IDs, newest first (decision 0012
    /// rule 12), with how many records can't be read, any of which may be one more. Never creates
    /// the file.
    pub fn unknown_outcomes(&self, since: &str, newest: usize) -> Result<Unconfirmed, StoreError> {
        let mut found = Unconfirmed {
            count: 0,
            newest: Vec::new(),
            unreadable: 0,
        };
        let Some(mut opened) = self.open_existing()? else {
            return Ok(found);
        };
        let tx = opened.conn.transaction().map_err(sqlite_error)?;
        if self.check(&tx, &opened.file)? == Found::Empty {
            return Ok(found);
        }
        // Both times are written by `betterstudio_protocol::time::rfc3339`, always the same
        // width, so comparing them as text compares the times.
        let unreadable = each_record(&tx, None, None, |stored, _| {
            let record = stored.record;
            let unknown = record
                .change
                .is_some_and(|change| change.state == ChangeState::Unknown);
            if unknown && stored.stale.is_none() && record.recorded_at.as_str() >= since {
                found.count += 1;
                if found.newest.len() < newest {
                    found.newest.push(record.id);
                }
            }
        })?;
        found.unreadable = unreadable;
        Ok(found)
    }

    /// The record with `id`, or `None` when the store doesn't hold it; one this build can't read
    /// is [`StoreError::Unreadable`]. Never creates the file.
    pub fn get(&self, id: &EvidenceId) -> Result<Option<Stored>, StoreError> {
        let Some(mut opened) = self.open_existing()? else {
            return Ok(None);
        };
        let tx = opened.conn.transaction().map_err(sqlite_error)?;
        if self.check(&tx, &opened.file)? == Found::Empty {
            return Ok(None);
        }
        tx.query_row(
            &format!("SELECT e.id, e.record, s.mark {RECORDS} WHERE e.id = ?1"),
            [id.as_str()],
            read_row,
        )
        .optional()
        .map_err(sqlite_error)?
        .transpose()
        .map_err(StoreError::Unreadable)
    }

    /// The records that match `filter`, newest first. One this build can't read is left out and
    /// counted, and hides no other. Never creates the file.
    pub fn list(&self, filter: &Filter) -> Result<Page, StoreError> {
        let mut page = Page {
            entries: Vec::new(),
            total: 0,
            unreadable: 0,
        };
        let Some(mut opened) = self.open_existing()? else {
            return Ok(page);
        };
        let tx = opened.conn.transaction().map_err(sqlite_error)?;
        if self.check(&tx, &opened.file)? == Found::Empty {
            return Ok(page);
        }
        let result = filter.result.map(word).transpose()?;
        let file = filter.file.as_deref().map(fold_file);
        let limit = usize::try_from(filter.limit).unwrap_or(usize::MAX);
        let unreadable = each_record(&tx, result, file, |stored, matches| {
            if matches {
                page.total += 1;
                if page.entries.len() < limit {
                    page.entries.push(stored);
                }
            }
        })?;
        page.unreadable = unreadable;
        Ok(page)
    }

    /// Marks the record with `id` stale. A record already marked keeps its first mark, and an
    /// ID the store doesn't hold marks nothing. It never reads the record, so one this build
    /// can't read is marked too. Never creates the file.
    pub fn mark_stale(&self, id: &EvidenceId, mark: &StaleMark) -> Result<(), StoreError> {
        let Some(mut opened) = self.open_existing()? else {
            return Ok(());
        };
        let tx = opened
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(sqlite_error)?;
        if self.check(&tx, &opened.file)? == Found::Empty {
            return Ok(());
        }
        tx.execute(
            "INSERT INTO stale (evidence, mark) SELECT e.seq, ?2 FROM evidence e WHERE e.id = ?1 \
             AND NOT EXISTS (SELECT 1 FROM stale s WHERE s.evidence = e.seq)",
            params![id.as_str(), mark_json(mark)?],
        )
        .map_err(sqlite_error)?;
        tx.commit().map_err(sqlite_error)
    }

    /// Checks the folder and every file SQLite would touch, without giving SQLite anything
    /// (module docs). `None` when the folder doesn't exist; otherwise this use's turn with the
    /// file, and whether the file exists.
    fn locate(&self) -> Result<Option<(Turn, bool)>, StoreError> {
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
        let turn = Turn::take(&file)?;
        let (wal, shm) = (folder.join(WAL_FILE), folder.join(SHM_FILE));
        // Links and the wrong kinds of entry first: nothing is read through them.
        let exists = regular_or_absent(&file)?;
        let journal = folder.join(JOURNAL_FILE);
        let has_journal = regular_or_absent(&journal)?;
        let (wal_found, shm_found) = (wal_file_at(&wal)?, wal_file_at(&shm)?);
        // Then what the files hold, read through `std::fs` only: the header first, so a file in
        // a newer format says so whatever lies beside it.
        if exists {
            check_header(&file)?;
        }
        if has_journal {
            refuse_super_journal(&journal)?;
        }
        if wal_found || shm_found {
            return Err(StoreError::Damaged(
                "a write-ahead log, which BetterStudio never writes, is beside it".to_string(),
            ));
        }
        Ok(Some((turn, exists)))
    }

    /// The file, opened, or `None` when it doesn't exist.
    fn open_existing(&self) -> Result<Option<Opened>, StoreError> {
        match self.locate()? {
            Some((turn, true)) => open(turn, false).map(Some),
            _ => Ok(None),
        }
    }

    /// The file, opened and created when it doesn't exist.
    fn open_or_create(&self) -> Result<Opened, StoreError> {
        match self.locate()? {
            Some((turn, _)) => open(turn, true),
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
        let pages: i64 = conn
            .pragma_query_value(None, "page_count", |row| row.get(0))
            .map_err(sqlite_error)?;
        // A write transaction counts the page 1 SQLite makes in memory for an empty file, so an
        // empty file is told by its length too.
        let length = fs::symlink_metadata(file)
            .map_err(|err| io_error("check .betterstudio/evidence.db", &err))?
            .len();
        if pages == 0 || length == 0 {
            return Ok(Found::Empty);
        }
        // check_header looked at these before SQLite opened the file; a hot journal SQLite has
        // rolled back since may have changed them.
        let application_id: i64 = conn
            .pragma_query_value(None, "application_id", |row| row.get(0))
            .map_err(sqlite_error)?;
        if application_id != APPLICATION_ID {
            return Err(StoreError::Damaged(
                "it isn't a BetterStudio evidence file".to_string(),
            ));
        }
        let format: i64 = conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .map_err(sqlite_error)?;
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
        let mut statement = conn
            .prepare("SELECT id FROM project")
            .map_err(sqlite_error)?;
        let ids = statement
            .query_map([], |row| row.get::<_, String>(0))
            .and_then(|rows| rows.collect::<Result<Vec<_>, _>>())
            .map_err(sqlite_error)?;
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
        tx.pragma_update(None, "application_id", APPLICATION_ID)
            .and_then(|()| tx.pragma_update(None, "user_version", FORMAT))
            .and_then(|()| tx.execute_batch(SCHEMA))
            .and_then(|()| {
                tx.execute(
                    "INSERT INTO project (id) VALUES (?1)",
                    [self.project.as_str()],
                )
            })
            .map_err(sqlite_error)?;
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

/// Whether anything is at `path`, the write-ahead log or its shared memory, refusing a link or
/// junction there with [`StoreError::UnsafeFolder`]. The store always uses
/// `journal_mode=DELETE`, so it never leaves either, and SQLite would open them (following links,
/// on Windows) and replay the log before any check of ours: the caller refuses anything else
/// found with [`StoreError::Damaged`].
fn wal_file_at(path: &Path) -> Result<bool, StoreError> {
    match fs::symlink_metadata(path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(io_error("check the files in .betterstudio", &err)),
        Ok(meta) if meta.file_type().is_symlink() => Err(StoreError::UnsafeFolder),
        Ok(_) => Ok(true),
    }
}

/// Refuses a journal that names a super-journal: rolling it back, SQLite would check that path,
/// read it and maybe delete it, wherever it is. A journal of one database never names one.
///
/// Another connection may commit and delete its journal after [`regular_or_absent`] saw it: one
/// whose name is gone, or (on Windows) is pending deletion while that connection still holds it
/// open, is no journal. One this process may not open at all, SQLite can't open to roll back
/// either.
fn refuse_super_journal(journal: &Path) -> Result<(), StoreError> {
    let reading = |err: io::Error| io_error("read .betterstudio/evidence.db-journal", &err);
    let mut opened = match File::open(journal) {
        Ok(opened) => opened,
        Err(err) if err.kind() == io::ErrorKind::NotFound || pending_deletion(&err) => {
            return Ok(());
        }
        Err(err) => return Err(reading(err)),
    };
    let length = opened.metadata().map_err(reading)?.len();
    if length < 16 {
        return Ok(());
    }
    // The journal's last 16 bytes: the name's length, its checksum, then the journal magic.
    let mut tail = [0u8; 16];
    opened.seek(SeekFrom::End(-16)).map_err(reading)?;
    opened.read_exact(&mut tail).map_err(reading)?;
    if tail[8..] == JOURNAL_MAGIC && tail[..4] != [0; 4] {
        return Err(StoreError::Damaged(
            "its journal names another journal file".to_string(),
        ));
    }
    Ok(())
}

/// Whether opening a file failed because it is being deleted: on Windows, a file deleted while
/// another process holds it open stays until that process closes it, and opening it meanwhile is
/// refused (`ERROR_ACCESS_DENIED`, or `ERROR_DELETE_PENDING`). Never on other systems, where the
/// name goes at once.
fn pending_deletion(err: &io::Error) -> bool {
    const ERROR_ACCESS_DENIED: i32 = 5;
    const ERROR_DELETE_PENDING: i32 = 303;
    cfg!(windows)
        && matches!(
            err.raw_os_error(),
            Some(ERROR_ACCESS_DENIED | ERROR_DELETE_PENDING)
        )
}

/// Checks SQLite's 100-byte header of a non-empty file before SQLite opens it: SQLite acts on
/// some of it on its first read (a write-ahead-log file opens `-wal` and `-shm`) before any check
/// of ours could run. An empty file is one SQLite has just made, and passes.
fn check_header(file: &Path) -> Result<(), StoreError> {
    let reading = |err: io::Error| io_error("read .betterstudio/evidence.db", &err);
    let mut opened = File::open(file).map_err(reading)?;
    if opened.metadata().map_err(reading)?.len() == 0 {
        return Ok(());
    }
    let mut header = [0u8; 100];
    if let Err(err) = opened.read_exact(&mut header) {
        return Err(if err.kind() == io::ErrorKind::UnexpectedEof {
            StoreError::Damaged("it is cut short".to_string())
        } else {
            reading(err)
        });
    }
    let number = |at: usize| {
        i64::from(i32::from_be_bytes([
            header[at],
            header[at + 1],
            header[at + 2],
            header[at + 3],
        ]))
    };
    if header[..16] != HEADER_MAGIC[..] {
        return Err(StoreError::Damaged(
            "it isn't an SQLite database".to_string(),
        ));
    }
    if number(68) != APPLICATION_ID {
        return Err(StoreError::Damaged(
            "it isn't a BetterStudio evidence file".to_string(),
        ));
    }
    let format = number(60);
    if format > FORMAT {
        return Err(StoreError::NewerFormat(format));
    }
    if header[18] != 1 || header[19] != 1 {
        return Err(StoreError::Damaged(
            "it is in write-ahead-log mode, which BetterStudio never uses".to_string(),
        ));
    }
    if format != FORMAT {
        return Err(StoreError::Damaged(format!("it says format {format}")));
    }
    Ok(())
}

/// Opens `turn`'s file with the store's flags and settings. Without `create`, a missing file
/// isn't made.
fn open(turn: Turn, create: bool) -> Result<Opened, StoreError> {
    let file = turn.file.clone();
    let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_NO_MUTEX
        | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    if create {
        flags |= OpenFlags::SQLITE_OPEN_CREATE;
    }
    // SQLite's default Windows VFS refuses paths over 1,040 bytes; this one is the same with a
    // 32,767-character limit, so a deep project folder works. SQLite's Unix VFS stops at 512
    // bytes and has no such twin, so on macOS a longer path is an error.
    #[cfg(windows)]
    let mut conn = Connection::open_with_flags_and_vfs(&file, flags, "win32-longpath")
        .map_err(sqlite_error)?;
    #[cfg(not(windows))]
    let mut conn = Connection::open_with_flags(&file, flags).map_err(sqlite_error)?;
    conn.busy_handler(Some(wait_for_lock(turn.left)))
        .map_err(sqlite_error)?;
    // First, before SQLite reads the file's schema: SQLite's advice for files that may not be
    // trusted.
    conn.pragma_update(None, "trusted_schema", false)
        .and_then(|()| conn.pragma_update(None, "cell_size_check", true))
        .and_then(|()| conn.pragma_update(None, "synchronous", "FULL"))
        .and_then(|()| conn.pragma_update(None, "journal_mode", "DELETE"))
        .map_err(sqlite_error)?;
    Ok(Opened {
        conn,
        file,
        _turn: turn,
    })
}

/// The busy handler for one connection, and so for one use of the store: it waits `left` of real
/// time in all, what waiting for its [`Turn`] left of [`BUSY_TIMEOUT`], over every lock the use
/// waits for (the schema read, `BEGIN IMMEDIATE`, the commit). SQLite's own busy timeout counts
/// only the sleeps it asks for, which last longer on Windows, as do its lock retries: there a 2 s
/// busy timeout took 3.2 s for one lock.
fn wait_for_lock(mut left: Duration) -> impl FnMut(i32) -> bool + Send + 'static {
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
fn schema_text(conn: &Connection) -> Result<Option<String>, StoreError> {
    conn.query_row(SCHEMA_TEXT, [], |row| row.get(0))
        .map_err(sqlite_error)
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

/// Marks every unmarked record `batch`'s change touched, then inserts its records, inside the
/// caller's transaction: the marks first, so a change never marks its own evidence (rule 9).
fn save(tx: &Transaction<'_>, batch: &Batch) -> Result<(), StoreError> {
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
        mark_touched(tx, &touched.tested, &mark_json(&mark)?)?;
    }
    for record in &batch.records {
        insert(tx, record)?;
    }
    Ok(())
}

/// A running note as the `running` table holds it: JSON with `operation` and `started_at`, and
/// `path` and `studio_id` when known.
fn note_json(note: &RunningNote) -> Result<String, StoreError> {
    let unwritable = |err: serde_json::Error| {
        StoreError::Io(format!("a running note couldn't be written: {err}"))
    };
    let mut fields = serde_json::Map::new();
    fields.insert(
        "operation".to_string(),
        serde_json::to_value(&note.operation).map_err(unwritable)?,
    );
    fields.insert(
        "started_at".to_string(),
        Value::from(note.started_at.as_str()),
    );
    if let Some(path) = &note.path {
        fields.insert("path".to_string(), Value::from(path.as_str()));
    }
    if let Some(studio_id) = &note.studio_id {
        fields.insert("studio_id".to_string(), Value::from(studio_id.as_str()));
    }
    serde_json::to_string(&Value::Object(fields)).map_err(unwritable)
}

/// A running note read back from [`note_json`]'s JSON, or `None` when it isn't one. A field this
/// build doesn't know is ignored: a later build's note still names its change.
fn parse_note(text: &str) -> Option<RunningNote> {
    let Ok(Value::Object(mut fields)) = serde_json::from_str::<Value>(text) else {
        return None;
    };
    let operation = serde_json::from_value(fields.remove("operation")?).ok()?;
    let Some(Value::String(started_at)) = fields.remove("started_at") else {
        return None;
    };
    let mut when_known = |name: &str| match fields.remove(name) {
        None => Some(None),
        Some(Value::String(text)) => Some(Some(text)),
        Some(_) => None,
    };
    Some(RunningNote {
        operation,
        started_at,
        path: when_known("path")?,
        studio_id: when_known("studio_id")?,
    })
}

/// Inserts `mark` for every unmarked record that tested what `touched` names.
fn mark_touched(tx: &Transaction<'_>, touched: &Tested, mark: &str) -> Result<(), StoreError> {
    let (kind, resource) = resource_key(&touched.resource);
    tx.execute(
        "INSERT INTO stale (evidence, mark) SELECT DISTINCT t.evidence, ?1 FROM tested t \
         WHERE t.kind = ?2 AND t.resource = ?3 \
         AND NOT EXISTS (SELECT 1 FROM stale s WHERE s.evidence = t.evidence)",
        params![mark, kind, resource],
    )
    .map_err(sqlite_error)?;
    if let (Some(studio_id), Some(path)) = (&touched.studio_id, &touched.path) {
        tx.execute(
            "INSERT INTO stale (evidence, mark) SELECT DISTINCT t.evidence, ?1 FROM tested t \
             WHERE t.studio_id = ?2 AND t.path = ?3 \
             AND NOT EXISTS (SELECT 1 FROM stale s WHERE s.evidence = t.evidence)",
            params![mark, studio_id, path.to_ascii_lowercase()],
        )
        .map_err(sqlite_error)?;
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
    )
    .map_err(sqlite_error)?;
    let seq = tx.last_insert_rowid();
    let mut statement = tx
        .prepare(
            "INSERT INTO tested (evidence, kind, resource, studio_id, path) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )
        .map_err(sqlite_error)?;
    for tested in &record.tested {
        let (kind, resource) = resource_key(&tested.resource);
        // A lookup key only: the record keeps the path as it was written.
        let path = tested.path.as_deref().map(str::to_ascii_lowercase);
        statement
            .execute(params![seq, kind, resource, tested.studio_id, path])
            .map_err(sqlite_error)?;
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

/// Gives `each` every record this build can read, newest first, and whether `result` (a word) and
/// `file` (folded) let it through, `None` for any. Returns how many it can't read. All of them are
/// read, whatever the filter: only reading one tells whether it can be.
fn each_record(
    tx: &Transaction<'_>,
    result: Option<String>,
    file: Option<String>,
    mut each: impl FnMut(Stored, bool),
) -> Result<u64, StoreError> {
    let mut statement = tx
        .prepare(&format!(
            "SELECT e.id, e.record, s.mark, {MATCHES} {RECORDS} ORDER BY e.seq DESC"
        ))
        .map_err(sqlite_error)?;
    let mut rows = statement
        .query(params![result, file])
        .map_err(sqlite_error)?;
    let mut unreadable = 0;
    while let Some(row) = rows.next().map_err(sqlite_error)? {
        match read_row(row).map_err(sqlite_error)? {
            Ok(stored) => each(stored, row.get(3).map_err(sqlite_error)?),
            Err(_) => unreadable += 1,
        }
    }
    Ok(unreadable)
}

/// A row of `e.id`, `e.record` and `s.mark`: the record and its mark, or why this build can't read
/// them. The why never holds the stored text, which could be anything.
fn read_row(row: &Row<'_>) -> rusqlite::Result<Result<Stored, String>> {
    let not_utf8 = |_| "its text isn't UTF-8".to_string();
    let (id, record, mark) = (row.get_ref(0)?, row.get_ref(1)?, row.get_ref(2)?);
    Ok((|| {
        stored(
            id.as_str().map_err(not_utf8)?,
            record.as_str().map_err(not_utf8)?,
            mark.as_str_or_null().map_err(not_utf8)?,
        )
    })())
}

/// The record saved under `id` and its mark, or why this build can't read them (decision 0012
/// rule 8). A file that came with its project can hold a record BetterStudio never made, so what
/// every record it saves keeps is checked again here: the format, the rules of `validate()` and
/// the ID. That doesn't tell a carefully forged record from a real one (rule 16).
fn stored(id: &str, record: &str, mark: Option<&str>) -> Result<Stored, String> {
    let record: EvidenceRecord =
        serde_json::from_str(record).map_err(|err| not_json("it", &err))?;
    if record.format_version != EVIDENCE_FORMAT_VERSION {
        return Err(format!(
            "it is in record format {}, and this version reads format {EVIDENCE_FORMAT_VERSION}",
            record.format_version
        ));
    }
    if record.id.as_str() != id {
        return Err("it names another ID than the one it was saved under".to_string());
    }
    record
        .validate()
        .map_err(|rule| format!("it breaks a rule every saved record keeps ({rule})"))?;
    let stale = mark
        .map(serde_json::from_str)
        .transpose()
        .map_err(|err| not_json("its stale mark", &err))?;
    Ok(Stored { record, stale })
}

/// Stored JSON that isn't what it should be. Says where, not what: the text could be anything.
fn not_json(what: &str, err: &serde_json::Error) -> String {
    format!(
        "{what} doesn't parse, at line {} column {}",
        err.line(),
        err.column()
    )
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
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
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

    /// `len` bytes that look random, the same every run.
    fn noise(len: usize) -> Vec<u8> {
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        (0..len)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                seed.to_le_bytes()[0]
            })
            .collect()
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

    /// A running note of `sync.write_script` for `path`, in Studio window `studio-1`.
    fn note(path: Option<&str>) -> RunningNote {
        RunningNote {
            operation: operation("sync.write_script"),
            started_at: AT.to_string(),
            path: path.map(str::to_string),
            studio_id: Some("studio-1".to_string()),
        }
    }

    /// A batch that saves `records` in place of running note `id`.
    fn instead_of(id: i64, records: Vec<EvidenceRecord>) -> Batch {
        Batch {
            finished: Some(id),
            ..batch(vec![], records)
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
        assert_eq!(
            store.begin("run-1", &note(Some("src/a.luau"))).as_ref(),
            Err(expected),
            "begin"
        );
        assert_eq!(store.finish(1).as_ref(), Err(expected), "finish");
        assert_eq!(store.cut_off("run-2").as_ref(), Err(expected), "cut_off");
        assert_eq!(
            store
                .record_cut_off(&instead_of(1, vec![one.clone()]))
                .as_ref(),
            Err(expected),
            "record_cut_off"
        );
        assert_eq!(
            store.unknown_outcomes(AT, 5).as_ref(),
            Err(expected),
            "unknown_outcomes"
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
            let text = sqlite_error(err).to_string();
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
                total: 0,
                unreadable: 0
            }
        );
        store.mark_stale(&id, &mark(StaleReason::Gone, AT)).unwrap();
        store.finish(1).unwrap();
        assert_eq!(store.cut_off("run-1").unwrap(), CutOff::default());
        assert_eq!(
            store.unknown_outcomes(AT, 5).unwrap(),
            Unconfirmed {
                count: 0,
                newest: Vec::new(),
                unreadable: 0
            }
        );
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
        assert_eq!(store.cut_off("run-1").unwrap(), CutOff::default());
        assert_eq!(store.unknown_outcomes(AT, 5).unwrap().count, 0);
        store.finish(1).unwrap();
        assert!(
            fs::symlink_metadata(&config).is_err(),
            ".betterstudio exists"
        );
    }

    // Decision 0012 rule 12: running notes, and the records of changes whose outcome was never
    // saved.

    /// The notes other runs than `run` left, all of which can be read.
    fn left(store: &EvidenceStore, run: &str) -> Vec<(i64, RunningNote)> {
        let found = store.cut_off(run).unwrap();
        assert_eq!(found.unreadable, 0);
        found.notes
    }

    /// Every running note in the file, read without the store: `(id, daemon_run, note)`.
    fn raw_notes(f: &Fixture) -> Vec<(i64, String, String)> {
        let raw = Connection::open(f.file()).unwrap();
        let mut statement = raw
            .prepare("SELECT id, daemon_run, note FROM running ORDER BY id")
            .unwrap();
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn a_note_survives_and_becomes_exactly_one_record() {
        let f = Fixture::new();
        let saved = note(Some("src/a.luau"));
        // Saving a note makes the file, as saving a record does.
        let id = f.store().begin("run-1", &saved).unwrap();
        // It holds the note's fields and nothing else, and names the run that saved it.
        let raw = raw_notes(&f);
        assert_eq!(raw.len(), 1);
        assert_eq!((raw[0].0, raw[0].1.as_str()), (id, "run-1"));
        let fields: Value = serde_json::from_str(&raw[0].2).unwrap();
        let mut keys: Vec<&str> = fields
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(keys, ["operation", "path", "started_at", "studio_id"]);

        // A new store value on the same folder, as after a restart: the note is another run's.
        let store = f.store();
        assert_eq!(left(&store, "run-1"), [], "its own run's notes");
        assert_eq!(left(&store, "run-2"), [(id, saved.clone())]);

        // Two uses read it; the first saves its record, the second saves nothing.
        let first = record_of(vec![file("src/a.luau")], EvidenceResult::Inconclusive);
        let second = record_of(vec![file("src/a.luau")], EvidenceResult::Inconclusive);
        assert_eq!(
            store.record_cut_off(&instead_of(id, vec![first.clone()])),
            Ok(true)
        );
        assert_eq!(
            store.record_cut_off(&instead_of(id, vec![second.clone()])),
            Ok(false)
        );
        assert_eq!(left(&store, "run-2"), []);
        assert!(raw_notes(&f).is_empty());
        let page = store.list(&all()).unwrap();
        assert_eq!(page.total, 1);
        assert_eq!(page.entries[0].record, first);
        assert_eq!(store.get(&second.id).unwrap(), None);
    }

    #[test]
    fn a_note_without_a_path_or_studio_comes_back_as_it_was() {
        let f = Fixture::new();
        let store = f.store();
        let bare = RunningNote {
            operation: operation("test.write"),
            started_at: AT.to_string(),
            path: None,
            studio_id: None,
        };
        let id = store.begin("run-1", &bare).unwrap();
        let fields: Value = serde_json::from_str(&raw_notes(&f)[0].2).unwrap();
        assert_eq!(
            fields,
            json!({ "operation": { "name": "test.write", "version": 1 }, "started_at": AT })
        );
        assert_eq!(left(&store, "run-2"), [(id, bare)]);
    }

    #[test]
    fn finish_and_a_saved_record_delete_only_their_own_note() {
        let f = Fixture::new();
        let store = f.store();
        let a = store.begin("run-1", &note(Some("src/a.luau"))).unwrap();
        let b = store.begin("run-1", &note(Some("src/b.luau"))).unwrap();
        let c = store.begin("run-1", &note(None)).unwrap();
        assert!(a < b && b < c, "{a} {b} {c}");
        store.finish(a).unwrap();
        // A note it doesn't hold: nothing to delete.
        store.finish(c + 100).unwrap();
        let mut done = batch(vec![], vec![pass(vec![file("src/c.luau")])]);
        done.finished = Some(c);
        store.record(&done).unwrap();
        assert_eq!(left(&store, "run-2"), [(b, note(Some("src/b.luau")))]);
    }

    #[test]
    fn notes_come_back_oldest_first_from_every_other_run() {
        let f = Fixture::new();
        let store = f.store();
        let one = store.begin("run-1", &note(Some("src/a.luau"))).unwrap();
        let two = store.begin("run-2", &note(Some("src/b.luau"))).unwrap();
        let three = store.begin("run-1", &note(Some("src/c.luau"))).unwrap();
        let ids =
            |run: &str| -> Vec<i64> { left(&store, run).into_iter().map(|(id, _)| id).collect() };
        assert_eq!(ids("run-3"), [one, two, three]);
        assert_eq!(ids("run-1"), [two]);
        assert_eq!(ids("run-2"), [one, three]);
    }

    #[test]
    fn a_note_that_cant_be_read_is_counted_and_hides_no_other() {
        let f = Fixture::new();
        let store = f.store();
        let first = store.begin("run-1", &note(Some("src/a.luau"))).unwrap();
        let raw = Connection::open(f.file()).unwrap();
        for bad in [
            "'not json'",
            "'[]'",
            "'{}'",
            // Text that isn't UTF-8.
            "CAST(x'7bff7d' AS TEXT)",
            // No operation, no time, and a path that isn't text.
            r#"'{"started_at":"2026-12-20T10:00:00.000Z"}'"#,
            r#"'{"operation":{"name":"test.write","version":1}}'"#,
            r#"'{"operation":{"name":"test.write","version":1},"started_at":"x","path":7}'"#,
        ] {
            raw.execute(
                &format!("INSERT INTO running (daemon_run, note) VALUES ('run-1', {bad})"),
                [],
            )
            .unwrap();
        }
        // A later build's note, with a field this one doesn't know.
        raw.execute(
            "INSERT INTO running (daemon_run, note) SELECT daemon_run, \
             json_set(note, '$.later', 1) FROM running WHERE id = ?1",
            [first],
        )
        .unwrap();
        let later = raw.last_insert_rowid();
        drop(raw);
        let last = store.begin("run-1", &note(Some("src/b.luau"))).unwrap();
        assert_eq!(
            store.cut_off("run-2").unwrap(),
            CutOff {
                notes: vec![
                    (first, note(Some("src/a.luau"))),
                    (later, note(Some("src/a.luau"))),
                    (last, note(Some("src/b.luau"))),
                ],
                unreadable: 7,
                more: false,
            }
        );
        // Its own run's notes aren't cut off, readable or not.
        assert_eq!(store.cut_off("run-1").unwrap(), CutOff::default());
    }

    /// A record of a change in `state`, recorded at `at`.
    fn change_record(state: ChangeState, at: &str) -> EvidenceRecord {
        let mut record = record_of(vec![file("src/a.luau")], EvidenceResult::Inconclusive);
        record.recorded_at = at.to_string();
        if let Some(change) = record.change.as_mut() {
            change.state = state;
        }
        record
    }

    #[test]
    fn unknown_outcomes_counts_unmarked_unknown_changes_since_a_time() {
        let f = Fixture::new();
        let store = f.store();
        let since = "2026-12-13T10:00:00.000Z";
        let old = change_record(ChangeState::Unknown, "2026-12-13T09:59:59.999Z");
        let synced = change_record(ChangeState::Synced, AT);
        let marked = change_record(ChangeState::Unknown, AT);
        let at_since = change_record(ChangeState::Unknown, since);
        let mut unknown: Vec<EvidenceRecord> = (0..6)
            .map(|_| change_record(ChangeState::Unknown, AT))
            .collect();
        let mut records = vec![old, synced, marked.clone(), at_since.clone()];
        records.append(&mut unknown.clone());
        for record in records {
            store.record(&batch(vec![], vec![record])).unwrap();
        }
        store
            .mark_stale(&marked.id, &mark(StaleReason::ChangedByOperation, AT))
            .unwrap();
        // A record without a change, as a test record may be, isn't counted either.
        let mut no_change = change_record(ChangeState::Unknown, AT);
        no_change.change = None;
        store.record(&batch(vec![], vec![no_change])).unwrap();

        let found = store.unknown_outcomes(since, 5).unwrap();
        assert_eq!(
            found.count, 7,
            "six, and the one at the start of the window"
        );
        unknown.reverse();
        let newest: Vec<EvidenceId> = unknown.iter().take(5).map(|r| r.id.clone()).collect();
        assert_eq!(found.newest, newest, "the newest five, newest first");
        let all = store.unknown_outcomes(since, 100).unwrap();
        assert_eq!(all.newest.len(), 7);
        assert_eq!(all.newest.last(), Some(&at_since.id));
        assert_eq!(all.unreadable, 0);
    }

    #[test]
    fn cut_off_reads_a_page_of_notes_at_a_time() {
        let f = Fixture::new();
        let store = f.store();
        store.begin("run-1", &note(Some("src/first.luau"))).unwrap();
        let mut raw = Connection::open(f.file()).unwrap();
        let tx = raw.transaction().unwrap();
        // Unreadable notes before the others don't fill the page, so they can't hide them.
        for i in 0..CUT_OFF_PAGE + 5 {
            tx.execute(
                "INSERT INTO running (daemon_run, note) VALUES ('run-1', 'not json')",
                [],
            )
            .unwrap();
            let text = note_json(&note(Some(&format!("src/{i}.luau")))).unwrap();
            tx.execute(
                "INSERT INTO running (daemon_run, note) VALUES ('run-1', ?1)",
                [text],
            )
            .unwrap();
        }
        tx.commit().unwrap();
        drop(raw);
        let page = store.cut_off("run-2").unwrap();
        assert_eq!(page.notes.len(), CUT_OFF_PAGE);
        assert!(page.more);
        assert_eq!(page.notes[0].1.path.as_deref(), Some("src/first.luau"));
        for (id, _) in &page.notes {
            store.finish(*id).unwrap();
        }
        let rest = store.cut_off("run-2").unwrap();
        assert_eq!(rest.notes.len(), 6, "the ones after the page");
        assert!(!rest.more);
        assert_eq!(rest.unreadable, u64::try_from(CUT_OFF_PAGE + 5).unwrap());
    }

    // Records this build can't read: a later version's, a damaged one or a planted one.

    /// Adds a row to `evidence` by hand, saved under `id`, and one saying it tested the file
    /// `src/a.luau`.
    fn plant(raw: &Connection, id: &str, record: &str) {
        raw.execute(
            "INSERT INTO evidence (id, result, record) VALUES (?1, 'pass', ?2)",
            [id, record],
        )
        .unwrap();
        raw.execute(
            "INSERT INTO tested (evidence, kind, resource, path) \
             VALUES (last_insert_rowid(), 'file', 'src/a.luau', 'src/a.luau')",
            [],
        )
        .unwrap();
    }

    /// Saves one good record of an unknown change, then plants a record with a field from a
    /// later build, which this one ignores, and one unreadable record of each sort. Returns the
    /// two good IDs, oldest first, and the unreadable ones with the text of why.
    fn planted(f: &Fixture) -> (Vec<EvidenceId>, Vec<(EvidenceId, &'static str)>) {
        let good = change_record(ChangeState::Unknown, AT);
        f.store()
            .record(&batch(vec![], vec![good.clone()]))
            .unwrap();
        let raw = Connection::open(f.file()).unwrap();
        // `record` with `edit` applied to its JSON, saved under its own ID.
        let edited = |edit: &dyn Fn(&mut Value)| {
            let record = change_record(ChangeState::Unknown, AT);
            let mut json = serde_json::to_value(&record).unwrap();
            edit(&mut json);
            plant(&raw, record.id.as_str(), &json.to_string());
            record.id
        };
        let later = edited(&|json| json["from_a_later_build"] = json!({ "a": 1 }));
        let mut bad = vec![
            (
                edited(&|json| json["format_version"] = json!(7)),
                "format 7",
            ),
            (edited(&|json| json["tested"] = json!([])), "nothing_tested"),
            (
                edited(&|json| json["result"] = json!("pass")),
                "result_not_worst_check",
            ),
            (edited(&|json| json["id"] = json!(new_id().as_str())), "ID"),
            (edited(&|json| json["kind"] = json!("rumour")), "line"),
        ];
        // A mark that isn't one: whether the record is stale can't be read.
        let marked = edited(&|_| {});
        raw.execute(
            "INSERT INTO stale (evidence, mark) SELECT seq, '{}' FROM evidence WHERE id = ?1",
            [marked.as_str()],
        )
        .unwrap();
        bad.push((marked, "line"));
        // Text that isn't UTF-8.
        let not_text = new_id();
        raw.execute(
            "INSERT INTO evidence (id, result, record) \
             VALUES (?1, 'pass', CAST(x'7bff7d' AS TEXT))",
            [not_text.as_str()],
        )
        .unwrap();
        bad.push((not_text, "UTF-8"));
        (vec![good.id, later], bad)
    }

    #[test]
    fn a_record_it_cant_read_is_counted_and_hides_no_other() {
        let f = Fixture::new();
        let store = f.store();
        let (good, bad) = planted(&f);
        let ids = |page: &Page| -> Vec<EvidenceId> {
            page.entries.iter().map(|s| s.record.id.clone()).collect()
        };
        let newest_first: Vec<EvidenceId> = good.iter().rev().cloned().collect();

        let page = store.list(&all()).unwrap();
        assert_eq!(ids(&page), newest_first);
        assert_eq!(page.total, 2, "only records it can read");
        assert_eq!(page.unreadable, 7);
        // The project's unreadable records are counted whatever the filter and the limit.
        let one = store
            .list(&Filter {
                file: Some("src/a.luau".to_string()),
                result: None,
                limit: 1,
            })
            .unwrap();
        assert_eq!((ids(&one).len(), one.total, one.unreadable), (1, 2, 7));

        let unknown = store.unknown_outcomes(AT, 5).unwrap();
        assert_eq!(unknown.newest, newest_first);
        assert_eq!((unknown.count, unknown.unreadable), (2, 7));

        for (id, why) in &bad {
            let err = store.get(id).unwrap_err();
            assert!(matches!(err, StoreError::Unreadable(_)), "{why}: {err:?}");
            let text = err.to_string();
            assert!(text.contains(".betterstudio/evidence.db"), "{text}");
            assert!(text.contains(why), "{why}: {text}");
            // Never the stored text, which could say anything.
            assert!(!text.contains("rumour"), "{text}");
        }
        for id in &good {
            assert_eq!(store.get(id).unwrap().unwrap().record.id, *id);
        }
    }

    #[test]
    fn a_record_it_cant_read_can_still_be_marked() {
        let f = Fixture::new();
        let store = f.store();
        let (_, bad) = planted(&f);
        let marks = || -> i64 {
            Connection::open(f.file())
                .unwrap()
                .query_row("SELECT count(*) FROM stale", [], |row| row.get(0))
                .unwrap()
        };
        assert_eq!(marks(), 1, "the planted one");
        store
            .mark_stale(&bad[0].0, &mark(StaleReason::Gone, AT))
            .unwrap();
        assert_eq!(marks(), 2);
        // A change to the file marks the rest that tested it, by the lookup rows alone: every
        // record but the one marked, the one with the planted mark and the one with no lookup row.
        store
            .record(&batch(vec![file("src/a.luau")], vec![]))
            .unwrap();
        assert_eq!(marks(), 2 + 9 - 3);
    }

    // Review fixes carried from Task 3.

    #[test]
    fn a_journal_gone_before_it_is_read_is_no_journal() {
        // Another connection committed and deleted its journal between the folder check and the
        // read: the journal's name is gone.
        let f = Fixture::new();
        let journal = f.config().join(JOURNAL_FILE);
        assert_eq!(refuse_super_journal(&journal), Ok(()));

        // On Windows a journal another process still holds open while it is deleted can't be
        // opened (it is pending deletion) and reads as gone too.
        let mut plain = vec![0xff; 512];
        plain.extend_from_slice(&[0; 8]);
        plain.extend_from_slice(&JOURNAL_MAGIC);
        fs::write(&journal, &plain).unwrap();
        let holder = File::open(&journal).unwrap();
        fs::remove_file(&journal).unwrap();
        assert_eq!(refuse_super_journal(&journal), Ok(()));
        drop(holder);
    }

    #[test]
    fn only_windows_errors_for_a_file_being_deleted_mean_no_journal() {
        // ERROR_ACCESS_DENIED and ERROR_DELETE_PENDING; elsewhere these numbers mean other things.
        for code in [5, 303] {
            let err = io::Error::from_raw_os_error(code);
            assert_eq!(pending_deletion(&err), cfg!(windows), "{code}: {err}");
        }
        // ERROR_SHARING_VIOLATION: someone holds it, and it stays.
        assert!(!pending_deletion(&io::Error::from_raw_os_error(32)));
        assert!(!pending_deletion(&io::Error::other("no code")));
    }

    #[test]
    fn a_value_of_the_wrong_type_is_damaged() {
        use rusqlite::types::Type;
        for err in [
            rusqlite::Error::InvalidColumnType(0, "id".to_string(), Type::Null),
            rusqlite::Error::FromSqlConversionFailure(0, Type::Blob, "not text".into()),
            rusqlite::Error::Utf8Error(0, String::from_utf8(vec![0xff]).unwrap_err().utf8_error()),
        ] {
            assert!(
                matches!(sqlite_error(err), StoreError::Damaged(_)),
                "a wrong type means a damaged file"
            );
        }
    }

    #[test]
    fn a_newer_format_with_a_write_ahead_log_beside_it_is_newer_format() {
        let f = Fixture::new();
        f.store()
            .record(&batch(vec![], vec![pass(vec![file("src/a.luau")])]))
            .unwrap();
        let raw = Connection::open(f.file()).unwrap();
        raw.pragma_update(None, "user_version", 2).unwrap();
        drop(raw);
        fs::write(f.config().join(WAL_FILE), noise(4096)).unwrap();
        let before = snapshot(&f.config());
        every_call_refuses(&f.store(), &StoreError::NewerFormat(2));
        assert_eq!(snapshot(&f.config()), before);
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
        // A copied project meets this once it has its own ID: the text says what to do.
        let text = StoreError::WrongProject.to_string();
        assert!(
            text.ends_with("delete it to start this project's own evidence"),
            "{text}"
        );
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
        let random = noise(8192);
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

    /// Waiting for the turn and then for SQLite's lock is one 2 s wait, not two.
    #[test]
    fn the_wait_for_a_turn_counts_in_the_two_seconds() {
        let f = Fixture::new();
        let store = f.store();
        store
            .record(&batch(vec![], vec![pass(vec![file("src/a.luau")])]))
            .unwrap();
        let second = batch(vec![], vec![pass(vec![file("src/b.luau")])]);

        let (turn, _) = store.locate().unwrap().unwrap();
        let holder = Connection::open(f.file()).unwrap();
        holder.execute_batch("BEGIN EXCLUSIVE").unwrap();
        let (result, waited) = std::thread::scope(|scope| {
            let waiting = scope.spawn(|| {
                let started = Instant::now();
                (store.record(&second), started.elapsed())
            });
            std::thread::sleep(Duration::from_millis(1500));
            drop(turn);
            waiting.join().unwrap()
        });
        assert_eq!(result, Err(StoreError::Busy));
        assert!(
            waited >= Duration::from_secs(1) && waited < Duration::from_secs(3),
            "waited {waited:?}"
        );
        holder.execute_batch("ROLLBACK").unwrap();
        drop(holder);
        store.record(&second).unwrap();
    }

    /// A use that wants the file again as soon as it is done waits behind the ones already waiting.
    #[test]
    fn turns_are_taken_in_order() {
        let f = Fixture::new();
        let file = f.file();
        let waiting = || QUEUES.lock().unwrap().get(&file).map_or(0, VecDeque::len);
        let had_it = AtomicBool::new(false);
        let turn = Turn::take(&file).unwrap();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let _turn = Turn::take(&file).unwrap();
                had_it.store(true, Ordering::SeqCst);
            });
            let until = Instant::now() + Duration::from_secs(1);
            while waiting() < 2 {
                assert!(Instant::now() < until, "the other use never got in line");
                std::thread::sleep(Duration::from_millis(1));
            }
            drop(turn);
            let _again = Turn::take(&file).unwrap();
            assert!(had_it.load(Ordering::SeqCst), "it was overtaken");
        });
        assert_eq!(waiting(), 0, "nothing is left in line");
    }

    /// Names the database for [`another_process_tries_the_lock`], which does nothing without it.
    const TRY_LOCK: &str = "BETTERSTUDIO_TEST_TRY_LOCK";

    /// Not a test by itself: [`a_second_use_keeps_the_first_ones_lock`] runs it in a process of
    /// its own, since a process never conflicts with its own POSIX locks.
    #[test]
    fn another_process_tries_the_lock() {
        let Some(file) = std::env::var_os(TRY_LOCK) else {
            return;
        };
        let conn = Connection::open(file).unwrap();
        conn.busy_timeout(Duration::ZERO).unwrap();
        match conn.execute_batch("BEGIN IMMEDIATE") {
            Ok(()) => println!("lock taken"),
            Err(err) => println!("lock refused: {:?}", err.sqlite_error_code()),
        }
    }

    /// On macOS and Linux, closing any descriptor of a file drops every lock the process holds on
    /// it, and the header check opens and closes the file: a second use must wait its turn first.
    #[test]
    fn a_second_use_keeps_the_first_ones_lock() {
        let f = Fixture::new();
        let store = f.store();
        store
            .record(&batch(vec![], vec![pass(vec![file("src/a.luau")])]))
            .unwrap();
        let mut writer = store.open_or_create().unwrap();
        let tx = writer
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .unwrap();

        let started = Instant::now();
        let second = std::thread::scope(|scope| {
            let second = scope.spawn(|| store.cut_off("other-run"));
            second.join().unwrap()
        });
        let waited = started.elapsed();

        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["another_process_tries_the_lock", "--nocapture"])
            .env(TRY_LOCK, f.file())
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&child.stdout);
        assert!(
            said.contains("lock refused: Some(DatabaseBusy)"),
            "another process took the lock the first use holds: {said}"
        );
        assert_eq!(second, Err(StoreError::Busy));
        assert!(
            waited >= Duration::from_secs(1) && waited < Duration::from_secs(3),
            "waited {waited:?}"
        );
        drop(tx);
        drop(writer);
        assert_eq!(store.cut_off("other-run"), Ok(CutOff::default()));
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
                                let batch = batch(vec![], vec![one.clone()]);
                                // On a slow disk the other thread can win the lock for the whole
                                // 2 s, over and over. `Busy` must have saved nothing: were the
                                // record there, saving it again would fail on its ID.
                                let saved = (0..20)
                                    .map(|_| store.record(&batch))
                                    .find(|saved| *saved != Err(StoreError::Busy));
                                assert_eq!(saved, Some(Ok(())));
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

    /// Every entry in `dir`, by name, with its bytes when it is a regular file.
    fn snapshot(dir: &Path) -> Vec<(std::ffi::OsString, Option<Vec<u8>>)> {
        let mut entries: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| {
                let path = entry.unwrap().path();
                let bytes = fs::symlink_metadata(&path)
                    .unwrap()
                    .is_file()
                    .then(|| fs::read(&path).unwrap());
                (path.file_name().unwrap().to_os_string(), bytes)
            })
            .collect();
        entries.sort();
        entries
    }

    /// Calls every store method that opens the file and checks each is refused as damaged.
    fn every_call_is_damaged(store: &EvidenceStore, case: &str) {
        let one = pass(vec![file("src/a.luau")]);
        for (call, result) in [
            (
                "record",
                store.record(&batch(vec![], vec![one.clone()])).err(),
            ),
            ("get", store.get(&one.id).err()),
            ("list", store.list(&all()).err()),
            (
                "mark_stale",
                store
                    .mark_stale(&one.id, &mark(StaleReason::Gone, AT))
                    .err(),
            ),
            (
                "begin",
                store.begin("run-1", &note(Some("src/a.luau"))).err(),
            ),
            ("finish", store.finish(1).err()),
            ("cut_off", store.cut_off("run-2").err()),
            (
                "record_cut_off",
                store
                    .record_cut_off(&instead_of(1, vec![one.clone()]))
                    .err(),
            ),
            ("unknown_outcomes", store.unknown_outcomes(AT, 5).err()),
        ] {
            assert!(
                matches!(result, Some(StoreError::Damaged(_))),
                "{case}, {call}: {result:?}"
            );
        }
    }

    /// A store of `id` holding one record, switched to write-ahead-log mode by hand, as no
    /// BetterStudio store ever is. `keep` holds a connection open with a frame still in the log.
    fn wal_mode_store(id: &str, keep: bool) -> (Fixture, Option<Connection>) {
        let f = Fixture::new();
        EvidenceStore::at(&f.config(), &project(id))
            .record(&batch(vec![], vec![pass(vec![file("src/a.luau")])]))
            .unwrap();
        let raw = Connection::open(f.file()).unwrap();
        let mode: String = raw
            .query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
        if !keep {
            return (f, None);
        }
        raw.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
        raw.execute(
            "INSERT INTO running (daemon_run, note) VALUES ('run-0', '{}')",
            [],
        )
        .unwrap();
        (f, Some(raw))
    }

    #[test]
    fn a_write_ahead_log_file_is_refused_and_left_alone() {
        // Another project's file in WAL mode: SQLite would open a -wal and -shm, and
        // journal_mode=DELETE would rewrite its header, before any check of ours.
        let (f, _) = wal_mode_store("proj-b", false);
        assert_eq!(fs::read(f.file()).unwrap()[18..20], [2, 2]);
        let before = snapshot(&f.config());
        every_call_is_damaged(&f.store(), "another project's WAL-mode file");
        assert_eq!(snapshot(&f.config()), before);

        // Ours, with a frame still in its -wal, as a crash leaves it: SQLite would replay it.
        let (source, raw) = wal_mode_store("proj-a", true);
        let f = Fixture::new();
        for name in [EVIDENCE_FILE, WAL_FILE] {
            fs::write(
                f.config().join(name),
                fs::read(source.config().join(name)).unwrap(),
            )
            .unwrap();
        }
        drop(raw);
        let before = snapshot(&f.config());
        every_call_is_damaged(&f.store(), "a -wal with frames");
        assert_eq!(snapshot(&f.config()), before);
    }

    #[test]
    fn a_planted_wal_or_shm_file_is_refused_and_left_alone() {
        for name in [WAL_FILE, SHM_FILE] {
            let f = Fixture::new();
            f.store()
                .record(&batch(vec![], vec![pass(vec![file("src/a.luau")])]))
                .unwrap();
            fs::write(f.config().join(name), noise(32_768)).unwrap();
            let before = snapshot(&f.config());
            every_call_is_damaged(&f.store(), name);
            assert_eq!(snapshot(&f.config()), before, "{name}");
        }

        // An empty evidence.db with a -wal beside it: SQLite would delete the -wal.
        let f = Fixture::new();
        fs::write(f.file(), b"").unwrap();
        fs::write(f.config().join(WAL_FILE), noise(4096)).unwrap();
        let before = snapshot(&f.config());
        every_call_is_damaged(&f.store(), "an empty file with a -wal");
        assert_eq!(snapshot(&f.config()), before);
    }

    #[test]
    fn a_wal_or_shm_link_is_refused() {
        let outside = tempfile::tempdir().unwrap();
        let target = outside.path().join("outside.bin");
        fs::write(&target, b"someone else's file").unwrap();

        // -shm as a link to an outside file, beside a WAL-mode file: SQLite would truncate the
        // target and write its shared memory there. Where file links can be made.
        let (f, _) = wal_mode_store("proj-a", false);
        if link_file(&target, &f.config().join(SHM_FILE)) {
            let before = fs::read(f.file()).unwrap();
            every_call_refuses(&f.store(), &StoreError::UnsafeFolder);
            assert_eq!(fs::read(f.file()).unwrap(), before);
        }

        // -wal as a junction (a symbolic link elsewhere) to an outside folder.
        let g = Fixture::new();
        g.store()
            .record(&batch(vec![], vec![pass(vec![file("src/a.luau")])]))
            .unwrap();
        link_folder(outside.path(), &g.config().join(WAL_FILE));
        let before = fs::read(g.file()).unwrap();
        every_call_refuses(&g.store(), &StoreError::UnsafeFolder);
        assert_eq!(fs::read(g.file()).unwrap(), before);

        assert_eq!(fs::read(&target).unwrap(), b"someone else's file");
        assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_journal_naming_a_super_journal_is_refused() {
        // A file outside the folder, named the way SQLite records a super-journal: the
        // journal's last bytes are the name, its length, a checksum and the journal magic.
        let outside = tempfile::tempdir().unwrap();
        let named = fs::canonicalize(outside.path())
            .unwrap()
            .join("super-journal");
        fs::write(&named, b"someone else's file").unwrap();
        let name = named.to_str().unwrap().as_bytes();
        let mut journal = JOURNAL_MAGIC.to_vec();
        journal.resize(512, 0);
        journal.extend_from_slice(&[0, 0, 0, 1]);
        journal.extend_from_slice(name);
        journal.extend_from_slice(&u32::try_from(name.len()).unwrap().to_be_bytes());
        let checksum = name.iter().map(|&byte| u32::from(byte)).sum::<u32>();
        journal.extend_from_slice(&checksum.to_be_bytes());
        journal.extend_from_slice(&JOURNAL_MAGIC);

        let f = Fixture::new();
        f.store()
            .record(&batch(vec![], vec![pass(vec![file("src/a.luau")])]))
            .unwrap();
        fs::write(f.config().join(JOURNAL_FILE), &journal).unwrap();
        let before = snapshot(&f.config());
        every_call_is_damaged(&f.store(), "a super-journal");
        assert_eq!(snapshot(&f.config()), before);
        assert_eq!(fs::read(&named).unwrap(), b"someone else's file");

        // A hot journal that names none is SQLite's crash recovery, and is allowed.
        let g = Fixture::new();
        g.store()
            .record(&batch(vec![], vec![pass(vec![file("src/a.luau")])]))
            .unwrap();
        let mut plain = vec![0xff; 512];
        plain.extend_from_slice(&[0; 8]);
        plain.extend_from_slice(&JOURNAL_MAGIC);
        fs::write(g.config().join(JOURNAL_FILE), &plain).unwrap();
        assert_eq!(g.store().list(&all()).unwrap().total, 1);
    }

    #[test]
    fn a_long_folder_with_spaces_and_accents_works() {
        let dir = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(dir.path()).unwrap();
        let mut nested = PathBuf::new();
        // Past 260 characters everywhere. On Windows, also past the 1,040 bytes SQLite's default
        // VFS takes. Elsewhere it stays under the 512 bytes SQLite's Unix VFS takes, and under
        // the 1,024 macOS does.
        let at_least = if cfg!(windows) { 1100 } else { 400 };
        while base.join(&nested).as_os_str().len() < at_least {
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
