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
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use betterstudio_protocol::digest::sha256_hex_of;
use betterstudio_protocol::{ErrorCode, OperationError};
use serde::Serialize;
use serde_json::{Value, json};

use super::answer::json_bytes;
use super::{ToolInfo, ToolRun, failure};

/// The most answers kept, and the most bytes they may take: as JSON, with the paths they depend on. The oldest go first.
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
/// one an agent gives. It fails only when the run is to end ([`ToolRun::check_time`]).
pub(super) fn look(run: &ToolRun<'_>, path: &str) -> Result<Seen, OperationError> {
    look_into(run, path, None)
}

/// The same, and copies the file into the new file `into`, if there is one that may be read. What is
/// seen is what is in the copy.
pub(super) fn look_and_copy(
    run: &ToolRun<'_>,
    path: &str,
    into: &Path,
) -> Result<Seen, OperationError> {
    look_into(run, path, Some(into))
}

fn look_into(run: &ToolRun<'_>, path: &str, into: Option<&Path>) -> Result<Seen, OperationError> {
    // There can be very many to look at.
    run.check_time()?;
    if path.contains(char::REPLACEMENT_CHARACTER) {
        // Its name isn't UTF-8, so this isn't quite where it is.
        return Ok(Seen::Unreadable);
    }
    match run.ctx().resolve_path(path) {
        Ok(checked) => read(run, checked.path(), into),
        // A name that no file can have, or a link that leads nowhere.
        Err(err) if err.code == ErrorCode::InvalidRequest || is_dangling(&err) => Ok(Seen::Missing),
        Err(_) => Ok(Seen::Outside),
    }
}

fn is_dangling(err: &OperationError) -> bool {
    let reason = err.details.as_ref().map(|details| &details["reason"]);
    reason == Some(&json!("dangling_link"))
}

/// Copies the file at a checked path into the new file `into`, as [`look_and_copy`] does.
pub(super) fn copy(run: &ToolRun<'_>, path: &Path, into: &Path) -> Result<Seen, OperationError> {
    read(run, path, Some(into))
}

/// Reads the file at a checked path.
fn read(run: &ToolRun<'_>, path: &Path, into: Option<&Path>) -> Result<Seen, OperationError> {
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
    let mut into = match into.map(File::create_new).transpose() {
        Ok(into) => into,
        Err(err) => return Err(not_copied(&err)),
    };
    let mut failed = None;
    let read = File::open(path).and_then(|file| {
        sha256_hex_of(UntilTheEnd {
            run,
            file: file.take(most + 1),
            into: into.as_mut(),
            failed: &mut failed,
        })
    });
    run.check_time()?;
    if let Some(err) = failed {
        return Err(not_copied(&err));
    }
    Ok(match read {
        Ok((_, bytes)) if bytes > most => Seen::TooBig,
        Ok((sha256, bytes)) => Seen::File { bytes, sha256 },
        Err(_) => Seen::Unreadable,
    })
}

fn not_copied(err: &io::Error) -> OperationError {
    failure(
        ErrorCode::Internal,
        format!("a private copy of the file couldn't be made: {err}"),
        json!({ "reason": "no_private_copy" }),
    )
}

/// Reads a file until the run is to end, and writes what it read to another.
struct UntilTheEnd<'r, R> {
    run: &'r ToolRun<'r>,
    file: R,
    into: Option<&'r mut File>,
    /// Why it couldn't be written.
    failed: &'r mut Option<io::Error>,
}

impl<R: Read> Read for UntilTheEnd<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.run.check_time().is_err() {
            return Err(io::ErrorKind::Other.into());
        }
        let read = self.file.read(buffer)?;
        if let Some(into) = &mut self.into
            && let Err(err) = into.write_all(&buffer[..read])
        {
            *self.failed = Some(err);
            return Err(io::ErrorKind::Other.into());
        }
        Ok(read)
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
    sources: Arc<[Source]>,
    answer: T,
    bytes: usize,
}

impl<T> Default for Kept<T> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

/// What has to be the same for an answer to count for this run, besides its files: `input` as the
/// agent gave it, and what else the answer `depends_on`: the files the input leads to, and the
/// program that did the work, with its version.
pub(super) fn key(
    run: &ToolRun<'_>,
    input: &impl Serialize,
    depends_on: &[&str],
) -> Result<String, OperationError> {
    let project = run.ctx().project_session()?.project_id();
    Ok(key_of(run.info, &json!(project), input, depends_on))
}

fn key_of(tool: &ToolInfo, project: &Value, input: &impl Serialize, depends_on: &[&str]) -> String {
    json!([tool.name, tool.version, project, input, depends_on]).to_string()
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
            (Arc::clone(&entry.sources), entry.answer.clone())
        };
        for source in &*sources {
            if look(run, &source.path)? != source.seen {
                return Ok(None);
            }
        }
        run.is_reused();
        Ok(Some(answer))
    }

    /// Keeps `answer`, unless one of its files couldn't be read whole.
    pub(super) fn keep(&self, key: String, sources: Vec<Source>, answer: &T) {
        let paths = sources
            .iter()
            .map(|source| source.path.len() + size_of::<Source>());
        let bytes = usize::try_from(json_bytes(answer)).unwrap_or(usize::MAX);
        let bytes = bytes.saturating_add(paths.sum());
        if bytes > MOST_BYTES || !sources.iter().all(|source| source.seen.is_known()) {
            return;
        }
        let mut entries = self.entries();
        entries.retain(|entry| entry.key != key);
        entries.push_back(Entry {
            key,
            sources: sources.into(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::Tool;
    use crate::tools::mesh_inspect::MeshInspect;

    #[test]
    fn a_key_changes_with_everything_an_answer_depends_on() {
        let tool = MeshInspect::default().info();
        let newer = ToolInfo {
            version: tool.version + 1,
            ..tool.clone()
        };
        let other = ToolInfo {
            name: "other.tool",
            ..tool.clone()
        };
        let (a, b) = (json!("a"), json!("b"));
        let keys = [
            key_of(&tool, &a, &a, &["a"]),
            key_of(&newer, &a, &a, &["a"]),
            key_of(&other, &a, &a, &["a"]),
            key_of(&tool, &b, &a, &["a"]),
            key_of(&tool, &a, &b, &["a"]),
            key_of(&tool, &a, &a, &["b"]),
        ];
        let different: std::collections::HashSet<_> = keys.iter().collect();
        assert_eq!(different.len(), keys.len(), "{keys:#?}");
        assert_eq!(keys[0], key_of(&tool, &a, &a, &["a"]));
    }
}
