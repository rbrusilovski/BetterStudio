//! Reading a person's files in a program of its own.
//!
//! A file can be made to take all the memory there is, or all the time, in ways nobody thought of. So
//! the daemon never reads one itself: it starts its own program again, only to read. That one is held
//! to a limit on its time and its memory from outside, as any [program](ToolRun::program_within) a tool
//! runs is, and a cancel ends it wherever it is. If a file breaks it, one run fails, and the daemon
//! goes on.
//!
//! It can't ask back. It decides nothing about what may be read: the daemon checks each path, and
//! gives it copies in a private folder. If it needs another file, it says so and ends, and is run again
//! with that one too.

use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use betterstudio_protocol::{ErrorCode, OperationError};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::mesh_report::{self, Task};
use super::{PROGRAM_OUTPUT_BYTES, ToolRun, ended_early, failure};
use crate::state::DAEMON_VERSION;

/// The argument that makes the program a reader. The folder comes after it.
const READ: &str = "read-files-for-the-daemon";

/// The longest answer it gives: the biggest one that is saved, and some words.
const MOST_SAID: usize = PROGRAM_OUTPUT_BYTES + (1 << 20);

/// The program to read with: this one, however it was started.
pub(super) fn this_program() -> io::Result<PathBuf> {
    if cfg!(target_os = "linux") {
        // Also right after an update has put another one in its place.
        Ok("/proc/self/exe".into())
    } else {
        std::env::current_exe()
    }
}

/// The program that reads, and the most memory it may use.
pub(super) struct Reader {
    pub program: PathBuf,
    pub memory: u64,
}

/// What a reader is asked.
#[derive(Debug, Serialize, Deserialize)]
struct Asked<T> {
    /// Of the BetterStudio that asks. Another one may be on the disk by now.
    version: String,
    what: T,
}

/// Runs a reader in its private `folder`. Gives what it found, and the bytes it gave with that.
pub(super) fn ask<T: DeserializeOwned>(
    run: &ToolRun<'_>,
    reader: &Reader,
    folder: &Path,
    what: &Task,
) -> Result<(T, Vec<u8>), OperationError> {
    let broke = |reason: &str, what: String| {
        failure(
            ErrorCode::Internal,
            format!(
                "BetterStudio's own program that reads files {what}. If BetterStudio was just \
                 updated, restart its daemon: `betterstudio daemon stop`"
            ),
            json!({ "reason": reason }),
        )
    };
    let asked = Asked {
        version: DAEMON_VERSION.into(),
        what,
    };
    serde_json::to_vec(&asked)
        .map_err(io::Error::other)
        .and_then(|asked| fs::write(folder.join("asked.json"), asked))
        .map_err(|err| no_private_copy(&format!("the private folder can't be written: {err}")))?;
    let mut command = Command::new(&reader.program);
    command.arg(READ).arg(folder);
    let mut said = match run.program_within(command, reader.memory, MOST_SAID) {
        Ok(ran) => ran.stdout,
        Err(err) if ended_early(&err) => return Err(err),
        Err(err) => {
            let reason = err
                .details
                .as_ref()
                .map(|details| details["reason"].clone());
            let reason = reason.unwrap_or_default();
            return Err(match reason.as_str().unwrap_or_default() {
                "too_much_memory" => too_much_memory(err, "reading", LIGHTER),
                // Nothing in the file is to blame.
                "tools_use_too_much_memory" | "program_killed" => err,
                "program_missing" | "program_not_started" => {
                    broke("reader_not_started", "couldn't be started".into())
                }
                _ => broke("reader_failed", format!("broke down ({})", err.message)),
            });
        }
    };
    let end = said.iter().position(|byte| *byte == b'\n');
    let end = end.unwrap_or(said.len());
    let found: Result<T, OperationError> = serde_json::from_slice::<Said<T>>(&said[..end])
        .map(Into::into)
        .map_err(|err| broke("reader_failed", format!("gave no usable answer ({err})")))?;
    said.drain(..said.len().min(end + 1));
    Ok((found?, said))
}

/// What a reader says in its first line.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Said<T> {
    Found(T),
    Failed(OperationError),
}

impl<T> From<Said<T>> for Result<T, OperationError> {
    fn from(said: Said<T>) -> Self {
        match said {
            Said::Found(found) => Ok(found),
            Said::Failed(err) => Err(err),
        }
    }
}

/// What helps with a file that is too much, whichever objects are asked about.
pub(super) const LIGHTER: &str = "Ask the person to move some of its objects to another file or, if one \
     object is most of it, to give that one fewer faces";

/// The refusal of a file because `work` on it needs too much memory. `help` says what to do.
pub(super) fn too_much_memory(err: OperationError, work: &str, help: &str) -> OperationError {
    let mut details = err.details.unwrap_or_default();
    details["field"] = json!("file");
    let most = details["limit_bytes"].as_u64().unwrap_or(0) as f64 / f64::from(1 << 30);
    failure(
        ErrorCode::InvalidRequest,
        format!(
            "{work} `file` takes more than {most:.1} GB of memory, the most it may use on this \
             computer. Running it again won't help. {help}"
        ),
        details,
    )
}

pub(super) fn no_private_copy(why: &str) -> OperationError {
    failure(
        ErrorCode::Internal,
        format!("mesh.inspect broke: {why}"),
        json!({ "reason": "no_private_copy" }),
    )
}

/// Reads files and gives the exit code, if this program was started for that. Every program that can
/// be the daemon calls this before anything else.
pub fn read_if_asked() -> Option<ExitCode> {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(OsStr::new(READ)) {
        return None;
    }
    let folder = PathBuf::from(args.next().unwrap_or_default());
    Some(match read(&folder) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{err}");
            ExitCode::FAILURE
        }
    })
}

fn read(folder: &Path) -> io::Result<()> {
    let asked = fs::read(folder.join("asked.json"))?;
    let asked: Asked<Task> = serde_json::from_slice(&asked)?;
    if asked.version != DAEMON_VERSION {
        return Err(io::Error::other("the daemon is another version"));
    }
    let mut out = io::BufWriter::new(io::stdout().lock());
    match mesh_report::work(folder, asked.what) {
        Ok((found, more)) => {
            serde_json::to_writer(&mut out, &Said::Found(found))?;
            out.write_all(b"\n")?;
            more.write(&mut out)?;
        }
        Err(err) => serde_json::to_writer(&mut out, &Said::<()>::Failed(err))?,
    }
    out.flush()
}
