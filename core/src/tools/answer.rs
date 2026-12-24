//! A tool's answer, and what happens to one that is too big to give.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use betterstudio_protocol::digest::{sha256_hex_of, sha256_hex_written};
use betterstudio_protocol::{
    ErrorCode, OperationError, OperationResult, TOOL_ANSWER_BYTES, Warning,
};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Value, json};

use crate::project::{CONFIG_DIR, Project, write_all_via_temp};

/// The folder in [`CONFIG_DIR`] that holds saved answers. Git ignores it, like all of that folder.
const ANSWERS_DIR: &str = "answers";

/// Room kept in the result envelope for everything but the answer and the warnings.
const ENVELOPE_ROOM: u64 = 1024;

/// The biggest file a tool may save. No agent reads more, and it bounds what one run can add to the
/// project folder.
pub(super) const MOST_SAVED: usize = 64 * 1024 * 1024;

/// How long a text in a result that is too big may stay.
const CUT_BYTES: usize = 1000;

/// What a tool returns: `answer`, or `saved` when the answer is too big to give here. Exactly one
/// of the two is there.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ToolOutput<T> {
    /// The tool's answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer: Option<T>,
    /// The file that holds the answer, as JSON of the same shape.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved: Option<SavedFile>,
    /// `true` when this is the answer of an earlier run. Everything it came from was looked at again
    /// just now, and is the same. Left out for a new answer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reused: bool,
}

/// A file BetterStudio saved in the project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct SavedFile {
    /// Where it is, relative to the project folder, with `/` separators.
    pub path: String,
    /// Its size in bytes.
    pub bytes: u64,
    /// The SHA-256 of its bytes, as 64 lowercase hex digits.
    pub sha256: String,
}

/// Counts what is written to it.
#[derive(Default)]
struct Count(u64);

impl Write for Count {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 += bytes.len() as u64;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// How long `value` is as JSON.
pub(super) fn json_bytes<T: Serialize + ?Sized>(value: &T) -> u64 {
    let mut count = Count::default();
    serde_json::to_writer(&mut count, value).map_or(u64::MAX, |()| count.0)
}

/// How long `value` is as JSON as it is saved.
pub(super) fn saved_bytes<T: Serialize + ?Sized>(value: &T) -> u64 {
    let mut count = Count::default();
    serde_json::to_writer_pretty(&mut count, value).map_or(u64::MAX, |()| count.0 + 1)
}

/// Writes JSON with each value on a line of its own, as `serde_json` indents it. That can do so only
/// while it writes a value, and a tool may have its answer as text already.
struct Indented<W> {
    into: W,
    depth: usize,
    /// Whether the last byte opened a list or an object. If it closes at once, it stays on its line.
    just_opened: bool,
    in_text: bool,
    is_escaped: bool,
}

impl<W: Write> Indented<W> {
    fn new(into: W) -> Self {
        Self {
            into,
            depth: 0,
            just_opened: false,
            in_text: false,
            is_escaped: false,
        }
    }

    fn byte(&mut self, byte: u8, found: &mut Vec<u8>) {
        if self.in_text {
            found.push(byte);
            self.in_text = self.is_escaped || byte != b'"';
            self.is_escaped = byte == b'\\' && !self.is_escaped;
            return;
        }
        let closes = matches!(byte, b']' | b'}');
        self.depth -= usize::from(closes);
        if self.just_opened != closes {
            self.new_line(found);
        }
        self.just_opened = matches!(byte, b'[' | b'{');
        self.depth += usize::from(self.just_opened);
        self.in_text = byte == b'"';
        found.push(byte);
        match byte {
            b',' => self.new_line(found),
            b':' => found.push(b' '),
            _ => {}
        }
    }

    fn new_line(&self, found: &mut Vec<u8>) {
        found.push(b'\n');
        found.resize(found.len() + 2 * self.depth, b' ');
    }
}

impl<W: Write> Write for Indented<W> {
    /// Takes a piece at a time, because an answer can come as one long text.
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let piece = &bytes[..bytes.len().min(64 * 1024)];
        let mut found = Vec::with_capacity(piece.len() * 2);
        for byte in piece {
            self.byte(*byte, &mut found);
        }
        self.into.write_all(&found)?;
        Ok(piece.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.into.flush()
    }
}

/// Writes `answer` as it is saved: indented, so that an agent can read part of it by lines.
fn write_answer<T: Serialize>(answer: &T, into: &mut dyn Write) -> io::Result<()> {
    let mut into = Indented::new(io::BufWriter::with_capacity(1 << 18, into));
    serde_json::to_writer(&mut into, answer)?;
    into.into.write_all(b"\n")?;
    into.flush()
}

/// Whether a result with this answer and these warnings stays within [`TOOL_ANSWER_BYTES`].
pub(crate) fn fits<T: Serialize>(answer: &T, warnings: &[Warning]) -> bool {
    let size = json_bytes(answer).saturating_add(json_bytes(warnings) + ENVELOPE_ROOM);
    size <= TOOL_ANSWER_BYTES
}

/// `answer` as `tool`'s output, saved to a file if the result would be over
/// [`TOOL_ANSWER_BYTES`] with it.
pub(super) fn give<T: Serialize>(
    project: &Project,
    tool: &str,
    answer: T,
    warnings: &[Warning],
) -> Result<ToolOutput<T>, OperationError> {
    if fits(&answer, warnings) {
        return Ok(ToolOutput {
            answer: Some(answer),
            saved: None,
            reused: false,
        });
    }
    // Neither made in memory nor kept from other runs meanwhile: the project's drive may be slow, or
    // never answer, and that must hold up nobody else.
    let saved = save_all(project, tool, "json", |into| write_answer(&answer, into))?;
    Ok(ToolOutput {
        answer: None,
        saved: Some(saved),
        reused: false,
    })
}

/// Saves `bytes` in the project's answers folder, as [`save_all`] does.
pub(crate) fn save(
    project: &Project,
    tool: &str,
    extension: &str,
    bytes: &[u8],
) -> Result<SavedFile, OperationError> {
    save_all(project, tool, extension, |into| into.write_all(bytes))
}

/// Saves all that `write` writes in the project's answers folder. It must write the same each time it is
/// called. The name comes from the tool and the bytes, so the same answer is saved once.
fn save_all(
    project: &Project,
    tool: &str,
    extension: &str,
    write: impl Fn(&mut dyn Write) -> io::Result<()>,
) -> Result<SavedFile, OperationError> {
    let (sha256, bytes) = sha256_hex_written(&write)
        .map_err(|err| cant_save(&format!("it couldn't be written as JSON: {err}")))?;
    if bytes > MOST_SAVED as u64 {
        return Err(cant_save(&format!(
            "it is {bytes} bytes, and the most is {MOST_SAVED}"
        )));
    }
    let name = format!("{tool}-{}.{extension}", &sha256[..16]);
    let folder = answers_folder(project.folder()).map_err(|err| cant_save(&err.to_string()))?;
    let file = folder.join(&name);
    // A file that is already right is left alone: on Windows it can't be replaced while an agent
    // reads it, or while another run saves the same answer.
    if !holds(&file, bytes, &sha256)
        && let Err(err) = write_all_via_temp(&folder, &name, |file| write(file))
        && !holds(&file, bytes, &sha256)
    {
        return Err(cant_save(&err.to_string()));
    }
    Ok(SavedFile {
        path: format!("{CONFIG_DIR}/{ANSWERS_DIR}/{name}"),
        bytes,
        sha256,
    })
}

/// Whether `file` is a real file, not a link, with exactly what has this size and digest.
fn holds(file: &Path, bytes: u64, sha256: &str) -> bool {
    let is_there = fs::symlink_metadata(file).is_ok_and(|m| m.is_file() && m.len() == bytes);
    let read = || sha256_hex_of(fs::File::open(file)?);
    is_there && read().is_ok_and(|found| found == (sha256.to_string(), bytes))
}

/// The project's answers folder, made if it isn't there. A project can come from anyone's
/// repository, so a link in its place is refused: it could lead out of the project.
fn answers_folder(project: &Path) -> io::Result<PathBuf> {
    let mut folder = project.to_path_buf();
    for name in [CONFIG_DIR, ANSWERS_DIR] {
        folder.push(name);
        match fs::create_dir(&folder) {
            Err(err) if err.kind() != io::ErrorKind::AlreadyExists => return Err(err),
            _ => {}
        }
        if !fs::symlink_metadata(&folder)?.is_dir() {
            return Err(io::Error::other(format!("{name} isn't a real folder")));
        }
    }
    Ok(folder)
}

fn cant_save(why: &str) -> OperationError {
    super::failure(
        ErrorCode::Internal,
        format!("the answer couldn't be saved in the project's {CONFIG_DIR}/{ANSWERS_DIR}: {why}"),
        json!({ "reason": "not_saved" }),
    )
}

/// `result`, no bigger than [`TOOL_ANSWER_BYTES`]. Answers are already saved by then, so what can
/// be too big is an error or a warning that quotes what the agent sent: its texts are cut.
pub(crate) fn fit(mut result: OperationResult) -> OperationResult {
    if json_bytes(&result) <= TOOL_ANSWER_BYTES {
        return result;
    }
    for error in &mut result.errors {
        cut(&mut error.message);
        if let Some(details) = &mut error.details {
            cut_all(details);
        }
    }
    for warning in &mut result.warnings {
        cut(&mut warning.message);
    }
    if json_bytes(&result) > TOOL_ANSWER_BYTES {
        for error in &mut result.errors {
            let mut details = json!({ "reason": "details_too_big" });
            if let Some(sandbox) = error
                .details
                .as_mut()
                .and_then(|all| all.get_mut("sandbox"))
            {
                details["sandbox"] = sandbox.take();
            }
            error.details = Some(details);
        }
    }
    result
}

fn cut_all(value: &mut Value) {
    match value {
        Value::String(text) => cut(text),
        Value::Array(items) => items.iter_mut().for_each(cut_all),
        Value::Object(fields) => fields.values_mut().for_each(cut_all),
        _ => {}
    }
}

fn cut(text: &mut String) {
    if text.len() > CUT_BYTES {
        let end = text.floor_char_boundary(CUT_BYTES);
        text.truncate(end);
        text.push_str("… (cut)");
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::sync::mpsc;
    use std::time::Duration;

    use betterstudio_protocol::AccessLevel;

    use super::*;
    use crate::project::InitOptions;

    /// A long answer that isn't written out before a drive has answered.
    struct Slow<'a> {
        /// How many more times it is written at once.
        fast: Cell<u32>,
        is_saving: &'a mpsc::Sender<()>,
        drive: &'a mpsc::Receiver<()>,
    }

    impl Serialize for Slow<'_> {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            match self.fast.get().checked_sub(1) {
                Some(fast) => self.fast.set(fast),
                None => {
                    self.is_saving.send(()).unwrap();
                    self.drive.recv().unwrap();
                }
            }
            serializer.serialize_str(&"a".repeat(100_000))
        }
    }

    #[test]
    fn a_drive_that_doesnt_answer_holds_up_only_its_own_project() {
        let folders = [1, 2].map(|_| tempfile::tempdir().unwrap());
        let [slow, other] = folders.each_ref().map(|folder| {
            Project::init(
                folder.path(),
                InitOptions {
                    roots: Vec::new(),
                    max_access: AccessLevel::ReadOnly,
                },
            )
            .unwrap()
        });
        std::thread::scope(|scope| {
            let (is_saving, saves) = mpsc::channel();
            let (answers, drive) = mpsc::channel();
            let slow = scope.spawn(move || {
                // Its length and its digest come first.
                let answer = Slow {
                    fast: Cell::new(2),
                    is_saving: &is_saving,
                    drive: &drive,
                };
                give(&slow, "a.tool", answer, &[]).map(|given| given.saved.unwrap())
            });
            saves.recv().unwrap();
            let (done, is_done) = mpsc::channel();
            scope.spawn(move || {
                let given = give(&other, "a.tool", "b".repeat(100_000), &[]);
                done.send(given.is_ok_and(|given| given.saved.is_some()))
            });
            let is_done = is_done.recv_timeout(Duration::from_secs(20));
            answers.send(()).unwrap();
            assert_eq!(is_done, Ok(true));
            assert_eq!(slow.join().unwrap().unwrap().bytes, 100_003);
        });
    }

    #[test]
    fn json_is_indented_as_serde_does() {
        for value in [
            json!({}),
            json!([]),
            json!("a, \"b\": [c]\\"),
            json!({ "a": [], "b": {}, "c": [[], [1, 2.5e-7, null], { "d": "e:{\\\"" }], "f\\": true }),
        ] {
            let mut text = Vec::new();
            write_answer(&value, &mut text).unwrap();
            let expected = serde_json::to_string_pretty(&value).unwrap() + "\n";
            assert_eq!(String::from_utf8(text).unwrap(), expected);
            assert_eq!(
                saved_bytes(&value),
                serde_json::to_vec_pretty(&value).unwrap().len() as u64 + 1
            );
        }
    }
}
