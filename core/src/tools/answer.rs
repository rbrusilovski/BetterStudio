//! A tool's answer, and what happens to one that is too big to give.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use betterstudio_protocol::digest::sha256_hex;
use betterstudio_protocol::{
    ErrorCode, OperationError, OperationResult, TOOL_ANSWER_BYTES, Warning,
};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Value, json};

use crate::project::{CONFIG_DIR, Project, write_via_temp};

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

impl io::Write for Count {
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

/// JSON with each value on a line of its own, as `serde_json` indents it. It can do that only while it
/// writes a value, and a tool may have its answer as text already.
fn indented(json: &[u8]) -> Vec<u8> {
    let mut found = Vec::with_capacity(json.len() * 2);
    let mut depth = 0;
    let mut in_text = false;
    let mut bytes = json.iter().copied().peekable();
    let new_line = |found: &mut Vec<u8>, depth: usize| {
        found.push(b'\n');
        found.resize(found.len() + 2 * depth, b' ');
    };
    while let Some(byte) = bytes.next() {
        if in_text {
            found.push(byte);
            match byte {
                b'\\' => found.extend(bytes.next()),
                b'"' => in_text = false,
                _ => {}
            }
            continue;
        }
        match byte {
            b'[' | b'{' => {
                found.push(byte);
                depth += 1;
                if !matches!(bytes.peek(), Some(b']' | b'}')) {
                    new_line(&mut found, depth);
                }
            }
            b']' | b'}' => {
                depth -= 1;
                if !matches!(found.last(), Some(b'[' | b'{')) {
                    new_line(&mut found, depth);
                }
                found.push(byte);
            }
            b',' => {
                found.push(byte);
                new_line(&mut found, depth);
            }
            b':' => found.extend(b": "),
            _ => {
                in_text = byte == b'"';
                found.push(byte);
            }
        }
    }
    found
}

/// `answer` as `tool`'s output, saved to a file if the result would be over
/// [`TOOL_ANSWER_BYTES`] with it.
pub(super) fn give<T: Serialize>(
    project: &Project,
    tool: &str,
    answer: T,
    warnings: &[Warning],
) -> Result<ToolOutput<T>, OperationError> {
    let size = json_bytes(&answer).saturating_add(json_bytes(warnings) + ENVELOPE_ROOM);
    if size <= TOOL_ANSWER_BYTES {
        return Ok(ToolOutput {
            answer: Some(answer),
            saved: None,
            reused: false,
        });
    }
    // It is in memory more than once here, so only one big answer at a time is.
    static BIG: Mutex<()> = Mutex::new(());
    let _one = BIG.lock().unwrap_or_else(PoisonError::into_inner);
    let text = serde_json::to_vec(&answer)
        .map_err(|err| cant_save(&format!("it couldn't be written as JSON: {err}")))?;
    drop(answer);
    // Indented, so that an agent can read part of it by lines.
    let mut text = indented(&text);
    text.push(b'\n');
    Ok(ToolOutput {
        answer: None,
        saved: Some(save(project, tool, "json", &text)?),
        reused: false,
    })
}

/// Saves `bytes` in the project's answers folder. The name comes from the tool and the bytes, so
/// the same answer is saved once.
pub(super) fn save(
    project: &Project,
    tool: &str,
    extension: &str,
    bytes: &[u8],
) -> Result<SavedFile, OperationError> {
    if bytes.len() > MOST_SAVED {
        return Err(cant_save(&format!(
            "it is {} bytes, and the most is {MOST_SAVED}",
            bytes.len()
        )));
    }
    let sha256 = sha256_hex(bytes);
    let name = format!("{tool}-{}.{extension}", &sha256[..16]);
    let folder = answers_folder(project.folder()).map_err(|err| cant_save(&err.to_string()))?;
    let file = folder.join(&name);
    // A file that is already right is left alone: on Windows it can't be replaced while an agent
    // reads it, or while another run saves the same answer.
    if !holds(&file, bytes)
        && let Err(err) = write_via_temp(&folder, &name, bytes)
        && !holds(&file, bytes)
    {
        return Err(cant_save(&err.to_string()));
    }
    Ok(SavedFile {
        path: format!("{CONFIG_DIR}/{ANSWERS_DIR}/{name}"),
        bytes: bytes.len() as u64,
        sha256,
    })
}

/// Whether `file` is a real file, not a link, with exactly these bytes.
fn holds(file: &Path, bytes: &[u8]) -> bool {
    fs::symlink_metadata(file).is_ok_and(|m| m.is_file() && m.len() == bytes.len() as u64)
        && fs::read(file).is_ok_and(|found| found == bytes)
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
            error.details = Some(json!({ "reason": "details_too_big" }));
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
    use super::*;

    #[test]
    fn json_is_indented_as_serde_does() {
        for value in [
            json!({}),
            json!([]),
            json!("a, \"b\": [c]\\"),
            json!({ "a": [], "b": {}, "c": [[], [1, 2.5e-7, null], { "d": "e:{\\\"" }], "f\\": true }),
        ] {
            let text = indented(&serde_json::to_vec(&value).unwrap());
            let expected = serde_json::to_vec_pretty(&value).unwrap();
            assert_eq!(
                String::from_utf8(text).unwrap(),
                String::from_utf8(expected).unwrap()
            );
            assert_eq!(
                saved_bytes(&value),
                serde_json::to_vec_pretty(&value).unwrap().len() as u64 + 1
            );
        }
    }
}
