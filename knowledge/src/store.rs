//! One snapshot on disk: a folder with `knowledge.db`, `NOTICES.txt` and `manifest.json`. It is
//! written once and then only read, so a reader never sees half of one.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use betterstudio_protocol::digest::sha256_hex;
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::error::{Error, ErrorKind, Result};
use crate::import::Record;
use crate::sources::Sources;

/// The snapshot's format, in the manifest and the database.
pub const FORMAT: u32 = 1;
/// "BSKN": marks a database as a snapshot, so a check can recognise one in a repository.
pub const APPLICATION_ID: i32 = 0x4253_4B4E;
/// The database's file name.
pub const DATABASE: &str = "knowledge.db";
/// The licenses' file name.
pub const NOTICES: &str = "NOTICES.txt";
/// The manifest's file name.
pub const MANIFEST: &str = "manifest.json";

/// Which way of turning sources into rows built a snapshot. Raise it with every change that gives
/// other rows for the same commits, so that `status` can say to fetch again. A test notices.
pub const REVISION: u32 = 1;

/// The content ids of what the pinned commits give with this [`REVISION`]: whole, and without row
/// 3b. A snapshot that says it is from those commits and has another one isn't what it says. A test
/// on the real snapshot (`tests/real_snapshot.rs`) fails until the one it has is right.
pub const EXPECTED: [&str; 2] = [
    "3bc8a0e8d64f6bf4ab70826c43fa6c7c04a3f33658083934d955fab0c78fde33",
    "b4c51894c08be18424d4bad04cef038502ae85f69fdb08c12082bd8a4943b1c7",
];

const SCHEMA: &str = include_str!("schema.sql");

/// Every table with the order its rows are hashed in.
const TABLES: [(&str, &str); 6] = [
    ("info", "key"),
    ("source", "id"),
    ("record", "id"),
    ("credit", "record, row"),
    ("symbol", "id"),
    ("engine_data", "symbol, field"),
];

/// One source as the snapshot holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotSource {
    /// Its short name, the first part of its records' ids.
    pub id: String,
    /// `owner/name` on GitHub.
    pub repository: String,
    /// The commit it was fetched at.
    pub commit: String,
    /// That commit's date.
    pub commit_date: String,
    /// When this computer fetched it.
    pub fetched_at: String,
    /// How many records it gave.
    pub records: u64,
}

/// `manifest.json`: what a snapshot is. Everything that can differ between two computers with the
/// same content (dates, file hashes) is here, not in the database.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// [`FORMAT`].
    pub format: u32,
    /// The [`REVISION`] that built it; 0 for a snapshot from before there was one.
    #[serde(default)]
    pub revision: u32,
    /// SHA-256 over the content. Two computers with the same one hold the same snapshot.
    pub content_id: String,
    /// The Studio build the engine reference is for.
    pub studio_build: String,
    /// Where it came from.
    pub sources: Vec<SnapshotSource>,
    /// How many names the engine reference defines.
    pub symbols: u64,
    /// Whether row 3b is in it.
    pub engine_data: bool,
    /// The database's SHA-256, to notice damage.
    pub database_sha256: String,
    /// The notices' SHA-256.
    pub notices_sha256: String,
}

/// How a snapshot compares with what a fetch would make now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// The same.
    Expected,
    /// From other commits than this build pins, or turned into rows in another way.
    OutOfDate,
    /// It says it is from the pinned commits, but they give something else.
    Wrong,
}

impl Manifest {
    /// Whether a snapshot is what a fetch would make now: from the commits this build pins, and
    /// turned into rows the same way.
    pub fn is_up_to_date(&self) -> bool {
        let pinned = Sources::pinned().repositories;
        self.revision == REVISION
            && pinned.len() == self.sources.len()
            && pinned
                .iter()
                .zip(&self.sources)
                .all(|(pin, source)| pin.name == source.repository && pin.commit == source.commit)
    }

    /// Whether anything vouches for its content: this build expects exactly that, or it passed the
    /// comparison on this computer ([`crate::worse`]). `passed` is the content id that did, as the
    /// knowledge folder has it beside the copy's name. So a copy with other content can't have it.
    pub fn is_checked(&self, passed: Option<&str>) -> bool {
        EXPECTED.contains(&self.content_id.as_str()) || passed == Some(&*self.content_id)
    }

    /// Whether it is up to date, and whether its content is right too.
    pub fn standing(&self) -> Standing {
        match (self.is_up_to_date(), &self.content_id) {
            (false, _) => Standing::OutOfDate,
            (true, id) if EXPECTED.contains(&id.as_str()) => Standing::Expected,
            (true, _) => Standing::Wrong,
        }
    }
}

/// What a new snapshot is made of.
pub struct Content<'a> {
    /// The Studio build the engine reference is for.
    pub studio_build: &'a str,
    /// Where it came from; `records` is counted while writing.
    pub sources: Vec<SnapshotSource>,
    /// Every record.
    pub records: &'a [Record],
    /// `NOTICES.txt`.
    pub notices: &'a str,
    /// Whether to store row 3b.
    pub engine_data: bool,
}

/// A field of row 3b, or the news that it was removed.
#[derive(Debug, Clone, PartialEq)]
pub enum EngineData {
    /// The fields, by name. Empty when the reference gives none.
    Fields(serde_json::Map<String, serde_json::Value>),
    /// This snapshot has no engine data: [`MISSING_WITHOUT_ENGINE_DATA`] can't be answered.
    Removed,
}

/// What nobody can look up once row 3b is removed.
pub const MISSING_WITHOUT_ENGINE_DATA: [&str; 7] = [
    "signatures (parameter names, types, defaults and return types)",
    "property types",
    "security and capabilities",
    "inheritance",
    "tags, the Deprecated tag included",
    "enum item values",
    "thread safety, serialization and the other engine fields",
];

/// A record as an answer needs it: with its source, date and credits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredRecord {
    /// Its id.
    pub id: String,
    /// `page`, `engine` or `code`.
    pub kind: String,
    /// `roblox`, `community` or `ours`.
    pub words: String,
    /// Its title.
    pub title: String,
    /// Its address at the fetched commit.
    pub link: String,
    /// Its text; empty for the engine reference.
    pub text: String,
    /// Refused sources it drew on.
    pub leads: Vec<String>,
    /// Where it came from and when.
    pub source: SnapshotSource,
    /// `(covers, license, line)` for each credit it needs.
    pub credits: Vec<(String, String, String)>,
}

/// An open snapshot. It keeps working when a newer one replaces it.
#[derive(Debug)]
pub struct Snapshot {
    folder: PathBuf,
    manifest: Manifest,
    manifest_sha256: String,
    db: Connection,
}

/// How to repair any problem with a snapshot.
pub(crate) const FETCH_AGAIN: &str = "Run `betterstudio knowledge fetch` in a terminal";

pub(crate) fn damaged(what: impl std::fmt::Display) -> Error {
    Error {
        why: Some(what.to_string()),
        ..Error::new(
            ErrorKind::Damaged,
            format!("this computer's knowledge snapshot is damaged ({what}). {FETCH_AGAIN}"),
        )
    }
}

/// A database problem while reading a snapshot. SQLite's own text can name the file with its whole
/// folder, so only its kind is told.
pub(crate) fn unreadable(err: rusqlite::Error) -> Error {
    match err.sqlite_error_code() {
        Some(code) => damaged(format!("{DATABASE} can't be read: {code:?}")),
        None => damaged(format!("{DATABASE} can't be read")),
    }
}

/// A database problem while writing one, such as a full disk.
fn unwritable(err: rusqlite::Error) -> Error {
    Error::new(
        ErrorKind::Io,
        format!("couldn't write the new snapshot: {err}"),
    )
}

fn json(value: &(impl Serialize + ?Sized)) -> String {
    serde_json::to_string(value).expect("plain text values always serialize")
}

/// Writes a whole snapshot into `folder`, which must exist and hold no other.
pub fn write(folder: &Path, content: Content<'_>) -> Result<Manifest> {
    let path = folder.join(DATABASE);
    let mut db = Connection::open(&path).map_err(unwritable)?;
    fill(&mut db, &content).map_err(unwritable)?;
    finish(db, folder, content, REVISION)
}

/// The list to store. Without any text in it, a list only says how many parameters or returned
/// values there are, which is row 3b.
fn written(list: &[Option<String>], engine_data: bool) -> &[Option<String>] {
    if engine_data || list.iter().flatten().any(|text| !text.trim().is_empty()) {
        list
    } else {
        &[]
    }
}

fn fill(db: &mut Connection, content: &Content<'_>) -> rusqlite::Result<()> {
    // Nothing else reads the file until it is finished, and a failed one is thrown away.
    db.pragma_update(None, "journal_mode", "OFF")?;
    db.pragma_update(None, "synchronous", "OFF")?;
    db.pragma_update(None, "foreign_keys", "ON")?;
    db.pragma_update(None, "application_id", APPLICATION_ID)?;
    db.pragma_update(None, "user_version", FORMAT)?;
    let tx = db.transaction()?;
    tx.execute_batch(SCHEMA)?;
    tx.execute(
        "INSERT INTO info VALUES ('studio_build', ?1)",
        [content.studio_build],
    )?;
    {
        let mut add = tx.prepare("INSERT INTO source VALUES (?1, ?2, ?3, ?4)")?;
        for source in &content.sources {
            add.execute(params![
                source.id,
                source.repository,
                source.commit,
                source.commit_date
            ])?;
        }
        let mut add_record = tx.prepare(
            "INSERT INTO record VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        )?;
        let mut add_credit = tx.prepare("INSERT INTO credit VALUES (?1, ?2, ?3, ?4, ?5)")?;
        let mut add_symbol =
            tx.prepare("INSERT INTO symbol VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)")?;
        let mut add_data = tx.prepare("INSERT INTO engine_data VALUES (?1, ?2, ?3)")?;
        for r in content.records {
            add_record.execute(params![
                r.id,
                r.source,
                r.path,
                r.kind.name(),
                r.words.name(),
                r.title,
                r.link,
                r.front_matter,
                r.text,
                r.same_text_as,
                json(&r.leads),
                r.passages_left_out
            ])?;
            for c in &r.credits {
                if c.row == "3b" && !content.engine_data {
                    continue;
                }
                add_credit.execute(params![r.id, c.row, c.covers, c.license, c.line])?;
            }
            for (position, s) in (0_i64..).zip(&r.symbols) {
                add_symbol.execute(params![
                    s.id,
                    r.id,
                    position,
                    s.kind,
                    s.name,
                    s.summary,
                    s.description,
                    s.deprecation_message,
                    json(written(&s.parameter_text, content.engine_data)),
                    json(written(&s.return_text, content.engine_data))
                ])?;
                if content.engine_data {
                    for (field, value) in &s.engine_data {
                        add_data.execute(params![s.id, field, json(value)])?;
                    }
                }
            }
        }
    }
    tx.commit()
}

/// Closes the database, writes the notices and then the manifest, each safely on disk.
fn finish(db: Connection, folder: &Path, content: Content<'_>, revision: u32) -> Result<Manifest> {
    let mut sources = content.sources;
    for source in &mut sources {
        source.records =
            count(&db, "record WHERE source = ?1", &[&source.id]).map_err(unwritable)?;
    }
    let mut manifest = Manifest {
        format: FORMAT,
        revision,
        content_id: content_id(&db).map_err(unwritable)?,
        studio_build: content.studio_build.into(),
        sources,
        symbols: count(&db, "symbol", &[]).map_err(unwritable)?,
        engine_data: content.engine_data,
        database_sha256: String::new(),
        notices_sha256: sha256_hex(content.notices.as_bytes()),
    };
    db.close().map_err(|(_, err)| unwritable(err))?;
    let path = folder.join(DATABASE);
    // Writable, because Windows only flushes a file opened for writing.
    File::options()
        .write(true)
        .open(&path)
        .and_then(|file| file.sync_all())
        .map_err(|err| Error::io("save the new snapshot", &err))?;
    manifest.database_sha256 = file_sha256(&path)?;
    write_new(&folder.join(NOTICES), content.notices.as_bytes())?;
    write_new(&folder.join(MANIFEST), json(&manifest).as_bytes())?;
    Ok(manifest)
}

fn count(db: &Connection, from: &str, args: &[&dyn rusqlite::ToSql]) -> rusqlite::Result<u64> {
    db.query_row(&format!("SELECT count(*) FROM {from}"), args, |row| {
        row.get::<_, i64>(0)
    })
    .map(|n| u64::try_from(n).unwrap_or(0))
}

/// Writes a file that must not exist yet, and waits until it is on disk.
pub(crate) fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    File::create_new(path)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .map_err(|err| Error::io("save a file of the snapshot", &err))
}

pub(crate) fn file_sha256(path: &Path) -> Result<String> {
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|mut file| file.read_to_end(&mut bytes))
        .map_err(|err| Error::io("read the snapshot", &err))?;
    Ok(sha256_hex(&bytes))
}

/// SHA-256 over every row of every table, in a fixed order. It doesn't depend on how SQLite lays
/// out the file, so it is the same on every computer.
fn content_id(db: &Connection) -> rusqlite::Result<String> {
    use rusqlite::types::ValueRef;
    let mut rows_digests = String::new();
    for (table, order) in TABLES {
        rows_digests.push_str(table);
        let mut read = db.prepare(&format!("SELECT * FROM {table} ORDER BY {order}"))?;
        let columns = read.column_count();
        let mut rows = read.query([])?;
        let mut row_bytes = Vec::new();
        while let Some(row) = rows.next()? {
            row_bytes.clear();
            for column in 0..columns {
                let (kind, bytes) = match row.get_ref(column)? {
                    ValueRef::Null => (b'n', Vec::new()),
                    ValueRef::Integer(n) => (b'i', n.to_string().into_bytes()),
                    ValueRef::Text(text) => (b't', text.to_vec()),
                    ValueRef::Real(_) | ValueRef::Blob(_) => (b'?', Vec::new()),
                };
                row_bytes.push(kind);
                row_bytes.extend((bytes.len() as u64).to_be_bytes());
                row_bytes.extend(bytes);
            }
            rows_digests.push('\n');
            rows_digests.push_str(&sha256_hex(&row_bytes));
        }
        rows_digests.push('\n');
    }
    Ok(sha256_hex(rows_digests.as_bytes()))
}

/// Whether the tables and the index are the ones of `schema.sql`, with nothing beside them, and the
/// index says what its table does. The content id covers only the rows: with two columns' names
/// swapped, the same rows give other answers.
fn is_built_right(db: &Connection) -> rusqlite::Result<bool> {
    let parts = |db: &Connection| -> rusqlite::Result<Vec<[Option<String>; 4]>> {
        db.prepare("SELECT type, name, tbl_name, sql FROM sqlite_schema ORDER BY type, name")?
            .query_map([], |row| {
                Ok([row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?])
            })?
            .collect()
    };
    let expected = Connection::open_in_memory()?;
    expected.execute_batch(SCHEMA)?;
    let index: String = db.query_row("PRAGMA integrity_check(symbol)", [], |row| row.get(0))?;
    Ok(parts(db)? == parts(&expected)? && index == "ok")
}

impl Snapshot {
    /// Opens the snapshot in `folder`. This checks that it is one this version can read, not that
    /// every byte is right: [`Snapshot::verify`] does that.
    pub fn open(folder: &Path) -> Result<Self> {
        let text = fs::read_to_string(folder.join(MANIFEST))
            .map_err(|err| damaged(format!("no {MANIFEST}: {err}")))?;
        let format = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|manifest| manifest.get("format")?.as_u64())
            .ok_or_else(|| damaged(format!("{MANIFEST} can't be read")))?;
        if format != u64::from(FORMAT) {
            let why = format!("in format {format}, and this BetterStudio reads format {FORMAT}");
            return Err(Error {
                why: Some(format!("it is {why}")),
                ..Error::new(
                    ErrorKind::Damaged,
                    format!("this computer's knowledge snapshot is {why}. {FETCH_AGAIN}"),
                )
            });
        }
        let manifest: Manifest = serde_json::from_str(&text)
            .map_err(|_| damaged(format!("{MANIFEST} can't be read")))?;
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let db = Connection::open_with_flags(folder.join(DATABASE), flags).map_err(unreadable)?;
        let pragma = |name| db.pragma_query_value(None, name, |row| row.get::<_, i64>(0));
        let marks = (
            pragma("application_id").map_err(unreadable)?,
            pragma("user_version").map_err(unreadable)?,
        );
        if marks != (i64::from(APPLICATION_ID), i64::from(FORMAT)) {
            return Err(damaged(format!("{DATABASE} isn't a snapshot")));
        }
        Ok(Self {
            folder: folder.into(),
            manifest,
            manifest_sha256: sha256_hex(text.as_bytes()),
            db,
        })
    }

    /// What it is and where it came from.
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// The SHA-256 of its manifest's file. That holds the hashes of the other two files, so together
    /// with [`Snapshot::verify`] it stands for every byte of the copy.
    pub(crate) fn manifest_sha256(&self) -> &str {
        &self.manifest_sha256
    }

    /// The folder it is in.
    pub(crate) fn folder(&self) -> &Path {
        &self.folder
    }

    /// Reads the whole snapshot again and checks that nothing in it has changed.
    pub fn verify(&self) -> Result<()> {
        for (name, expected) in [
            (DATABASE, &self.manifest.database_sha256),
            (NOTICES, &self.manifest.notices_sha256),
        ] {
            let found = file_sha256(&self.folder.join(name)).map_err(damaged)?;
            if &found != expected {
                return Err(damaged(format!("{name} isn't as it was saved")));
            }
        }
        if !is_built_right(&self.db).map_err(unreadable)? {
            return Err(damaged(format!("{DATABASE} isn't built as a snapshot is")));
        }
        if !self.manifest_agrees().map_err(unreadable)? {
            return Err(damaged(format!("{MANIFEST} isn't as it was saved")));
        }
        Ok(())
    }

    /// Whether the manifest says what the database does, in everything both hold.
    fn manifest_agrees(&self) -> rusqlite::Result<bool> {
        let (db, manifest) = (&self.db, &self.manifest);
        let mut read = db.prepare(
            "SELECT id, repository, commit_id, commit_date,
             (SELECT count(*) FROM record WHERE source = source.id) FROM source ORDER BY id",
        )?;
        let sources = read
            .query_map([], |row| {
                let records: i64 = row.get(4)?;
                Ok((
                    [row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?],
                    u64::try_from(records).unwrap_or(0),
                ))
            })?
            .collect::<rusqlite::Result<Vec<([String; 4], u64)>>>()?;
        let mut listed: Vec<([String; 4], u64)> = manifest
            .sources
            .iter()
            .cloned()
            .map(|s| ([s.id, s.repository, s.commit, s.commit_date], s.records))
            .collect();
        listed.sort();
        let studio_build: String = db.query_row(
            "SELECT value FROM info WHERE key = 'studio_build'",
            [],
            |row| row.get(0),
        )?;
        Ok(sources == listed
            && studio_build == manifest.studio_build
            && count(db, "symbol", &[])? == manifest.symbols
            && (count(db, "engine_data", &[])? > 0) == manifest.engine_data
            && content_id(db)? == manifest.content_id)
    }

    /// One record with everything an answer must show, or nothing when there is no such id.
    pub fn record(&self, id: &str) -> Result<Option<StoredRecord>> {
        let found = self
            .db
            .query_row(
                "SELECT source, kind, words, title, link, text, leads FROM record WHERE id = ?1",
                [id],
                |row| {
                    let text = |n| row.get::<_, String>(n);
                    Ok([
                        text(0)?,
                        text(1)?,
                        text(2)?,
                        text(3)?,
                        text(4)?,
                        text(5)?,
                        text(6)?,
                    ])
                },
            )
            .optional()
            .map_err(unreadable)?;
        let Some([source, kind, words, title, link, text, leads]) = found else {
            return Ok(None);
        };
        let source = self
            .manifest
            .sources
            .iter()
            .find(|known| known.id == source)
            .cloned()
            .ok_or_else(|| damaged("a record names a source it doesn't have"))?;
        let mut read = self
            .db
            .prepare("SELECT covers, license, line FROM credit WHERE record = ?1 ORDER BY row")
            .map_err(unreadable)?;
        let credits = read
            .query_map([id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .and_then(Iterator::collect)
            .map_err(unreadable)?;
        Ok(Some(StoredRecord {
            id: id.into(),
            kind,
            words,
            title,
            link,
            text,
            leads: serde_json::from_str(&leads).map_err(|_| damaged("a list can't be read"))?,
            source,
            credits,
        }))
    }

    /// One symbol's row 3b fields, or nothing when there is no such symbol.
    pub fn engine_data(&self, symbol: &str) -> Result<Option<EngineData>> {
        let known = count(&self.db, "symbol WHERE id = ?1", &[&symbol]).map_err(unreadable)?;
        if known == 0 {
            return Ok(None);
        }
        if !self.manifest.engine_data {
            return Ok(Some(EngineData::Removed));
        }
        let mut read = self
            .db
            .prepare("SELECT field, value FROM engine_data WHERE symbol = ?1")
            .map_err(unreadable)?;
        let mut rows = read.query([symbol]).map_err(unreadable)?;
        let mut fields = serde_json::Map::new();
        while let Some(row) = rows.next().map_err(unreadable)? {
            let (field, value): (String, String) = (
                row.get(0).map_err(unreadable)?,
                row.get(1).map_err(unreadable)?,
            );
            let value =
                serde_json::from_str(&value).map_err(|_| damaged("a field can't be read"))?;
            fields.insert(field, value);
        }
        Ok(Some(EngineData::Fields(fields)))
    }

    /// The database, for this crate's own reading.
    pub(crate) fn db(&self) -> &Connection {
        &self.db
    }

    /// Writes a copy into `folder` without row 3b: its fields, its credits and, because the copy
    /// is written fresh, any trace of them in the file.
    pub(crate) fn copy_without_engine_data(&self, folder: &Path) -> Result<Manifest> {
        self.verify()?;
        let path = folder.join(DATABASE);
        let db = Connection::open(&path).map_err(unwritable)?;
        let copy = |db: &Connection| -> rusqlite::Result<()> {
            db.pragma_update(None, "journal_mode", "OFF")?;
            db.pragma_update(None, "application_id", APPLICATION_ID)?;
            db.pragma_update(None, "user_version", FORMAT)?;
            db.execute_batch(SCHEMA)?;
            let from = self.folder.join(DATABASE);
            db.execute("ATTACH ?1 AS old", [from.to_string_lossy()])?;
            for (table, order) in TABLES {
                let keep = match table {
                    "engine_data" => continue,
                    "credit" => "WHERE row <> '3b'",
                    _ => "",
                };
                db.execute(
                    &format!(
                        "INSERT INTO main.{table} SELECT * FROM old.{table} {keep} ORDER BY {order}"
                    ),
                    [],
                )?;
            }
            // As `written` does for a new snapshot.
            for column in ["parameter_text", "return_text"] {
                db.execute(
                    &format!(
                        "UPDATE main.symbol SET {column} = '[]' WHERE NOT EXISTS
                         (SELECT 1 FROM json_each({column}) WHERE trim(value, char(9, 10, 13, 32)) <> '')"
                    ),
                    [],
                )?;
            }
            db.execute_batch("DETACH old; VACUUM")
        };
        copy(&db).map_err(unwritable)?;
        let notices = fs::read_to_string(self.folder.join(NOTICES))
            .map_err(|err| Error::io("read the snapshot's notices", &err))?;
        finish(
            db,
            folder,
            Content {
                studio_build: &self.manifest.studio_build,
                sources: self.manifest.sources.clone(),
                records: &[],
                notices: &notices,
                engine_data: false,
            },
            self.manifest.revision,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_is_checked_by_its_content_or_by_a_passed_comparison() {
        let checked = |content_id: &str, passed| manifest(content_id).is_checked(passed);
        for expected in EXPECTED {
            assert!(checked(expected, None));
        }
        let other = "0".repeat(64);
        assert!(!checked(&other, None));
        assert!(checked(&other, Some(&other)));
        // One that other content passed with says nothing.
        assert!(!checked(&other, Some(EXPECTED[0])));
    }

    fn manifest(content_id: &str) -> Manifest {
        Manifest {
            format: FORMAT,
            revision: REVISION,
            content_id: content_id.into(),
            studio_build: String::new(),
            sources: Vec::new(),
            symbols: 0,
            engine_data: true,
            database_sha256: String::new(),
            notices_sha256: String::new(),
        }
    }
}
