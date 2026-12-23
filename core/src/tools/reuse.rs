//! Giving an earlier answer again, for a tool that only reads files (spec §20).
//!
//! An answer is kept with every file it came from and what was in each. It is given again only for
//! the same tool, version, project, input and program, and only after every one of those files was
//! read again and is the same, byte for byte. Times and sizes alone never count. Never use this for
//! anything read from Studio: nothing here can tell that a place is still the same.
//!
//! Answers are kept in the daemon's memory, not in the project: a project's files can come from
//! anyone, so an answer found there couldn't be trusted.

use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use betterstudio_protocol::digest::sha256_hex_of;
use betterstudio_protocol::{ErrorCode, OperationError};
use serde::Serialize;
use serde_json::json;

use super::ToolRun;

/// The most answers kept, and the most bytes they may take as JSON. The oldest go first.
const MOST_KEPT: usize = 64;
const MOST_BYTES: usize = 64 * 1024 * 1024;

/// What was found where a file should be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Seen {
    /// A file with this in it.
    File { bytes: u64, sha256: String },
    /// Nothing, or something that isn't a file.
    Missing,
    /// It is outside the project or the session's scope, so nobody looked.
    Outside,
    /// It is over the tool's size limit.
    TooBig,
    /// It is there, but can't be read.
    Unreadable,
}

impl Seen {
    /// Whether this says for certain what an answer depends on.
    fn is_known(&self) -> bool {
        !matches!(self, Seen::TooBig | Seen::Unreadable)
    }
}

/// Looks at the file at `path`, a path the tool learned while it ran. It is held to the same rules as
/// one an agent gives. The only error is that time is up.
pub(super) fn look(run: &ToolRun<'_>, path: &str) -> Result<Seen, OperationError> {
    if path.contains(char::REPLACEMENT_CHARACTER) {
        // Its name isn't UTF-8, so this isn't quite where it is.
        return Ok(Seen::Unreadable);
    }
    match run.ctx().resolve_path(path) {
        Ok(checked) => read(run, checked.path()),
        // A name that no file can have, or a link that leads nowhere.
        Err(err) if err.code == ErrorCode::InvalidRequest || is_dangling(&err) => Ok(Seen::Missing),
        Err(_) => Ok(Seen::Outside),
    }
}

fn is_dangling(err: &OperationError) -> bool {
    let reason = err.details.as_ref().map(|details| &details["reason"]);
    reason == Some(&json!("dangling_link"))
}

/// Reads the file at a checked path.
pub(super) fn read(run: &ToolRun<'_>, path: &Path) -> Result<Seen, OperationError> {
    let most = run.info.file_bytes.unwrap_or(0);
    let found = match fs::metadata(path) {
        Ok(found) => found,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Seen::Missing),
        Err(_) => return Ok(Seen::Unreadable),
    };
    if !found.is_file() {
        return Ok(Seen::Missing);
    }
    if found.len() > most {
        return Ok(Seen::TooBig);
    }
    let read = File::open(path).and_then(|file| {
        let file = file.take(most + 1);
        sha256_hex_of(UntilTimeIsUp { run, file })
    });
    run.check_time()?;
    Ok(match read {
        Ok((_, bytes)) if bytes > most => Seen::TooBig,
        Ok((sha256, bytes)) => Seen::File { bytes, sha256 },
        Err(_) => Seen::Unreadable,
    })
}

struct UntilTimeIsUp<'r, R> {
    run: &'r ToolRun<'r>,
    file: R,
}

impl<R: Read> Read for UntilTimeIsUp<'_, R> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if self.run.check_time().is_err() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.file.read(into)
    }
}

/// A file an answer came from.
#[derive(Debug, Clone)]
pub(super) struct Source {
    /// As [`look`] takes it.
    pub path: String,
    pub seen: Seen,
}

/// The answers one tool may give again.
#[derive(Debug)]
pub(super) struct Kept<T>(Mutex<VecDeque<Entry<T>>>);

#[derive(Debug)]
struct Entry<T> {
    key: String,
    sources: Vec<Source>,
    answer: T,
    bytes: usize,
}

impl<T> Default for Kept<T> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

/// What has to be the same for an answer to count for this run, besides its files: `input` as the
/// agent gave it, and the `program` that did the work, with its version.
pub(super) fn key(
    run: &ToolRun<'_>,
    input: &impl Serialize,
    program: &[&str],
) -> Result<String, OperationError> {
    let project = run.ctx().project_session()?.project_id();
    let parts = json!([run.info.name, run.info.version, project, input, program]);
    Ok(parts.to_string())
}

impl<T: Clone + Serialize> Kept<T> {
    /// The answer kept for `key`, if every file it came from is still the same.
    pub(super) fn get(&self, run: &ToolRun<'_>, key: &str) -> Result<Option<T>, OperationError> {
        // Not while files are read, which can take a while: another run may want its own answer.
        let (sources, answer) = {
            let entries = self.entries();
            let Some(entry) = entries.iter().find(|entry| entry.key == key) else {
                return Ok(None);
            };
            (entry.sources.clone(), entry.answer.clone())
        };
        for source in &sources {
            if look(run, &source.path)? != source.seen {
                return Ok(None);
            }
        }
        run.is_reused();
        Ok(Some(answer))
    }

    /// Keeps `answer`, unless one of its files couldn't be read whole.
    pub(super) fn keep(&self, key: String, sources: Vec<Source>, answer: &T) {
        let bytes = serde_json::to_vec(answer).map_or(usize::MAX, |json| json.len());
        if bytes > MOST_BYTES || !sources.iter().all(|source| source.seen.is_known()) {
            return;
        }
        let mut entries = self.entries();
        entries.retain(|entry| entry.key != key);
        entries.push_back(Entry {
            key,
            sources,
            answer: answer.clone(),
            bytes,
        });
        while entries.len() > MOST_KEPT
            || entries.iter().map(|entry| entry.bytes).sum::<usize>() > MOST_BYTES
        {
            entries.pop_front();
        }
    }

    fn entries(&self) -> std::sync::MutexGuard<'_, VecDeque<Entry<T>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
