//! Reading a package's files, without following a link or reading past a limit.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use crate::check::OTHER_TOKENS;
use crate::finding::{Findings, Refused};
use crate::forms::{MOST_PATH_CHARS, path_problem};
use crate::text::line_at;
use crate::{LICENSES_FILE, MANIFEST_FILE};

/// The most files in a package.
pub const MOST_FILES: usize = 100;
/// The largest `skill.toml` and `licenses.json`, in bytes, with plain line endings.
pub const MOST_INDEX_BYTES: usize = 64 * 1024;
/// The largest part, in bytes. Not a limit of its own: a byte costs at least a third of a token, so
/// a longer part is over every part's token limit. It must never go down, or a version that a lock
/// file already names could no longer be read.
const MOST_PART_BYTES: usize = 3 * OTHER_TOKENS;
/// The most folders looked into. Empty ones are ignored, so without this a package could hold any
/// number of them.
const MOST_FOLDERS: usize = 1000;

/// How line endings are read (0019 rule 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LineEndings {
    /// A folder that Git may have checked out on Windows: CRLF is read as LF.
    Folder,
    /// An installed copy: every byte counts, and it has only LF.
    Copy,
}

/// The paths of the files in `folder`, sorted. Refuses it if one can't be in a package.
pub(crate) fn list(folder: &Path) -> Result<Vec<String>, Refused> {
    let mut found = Findings::default();
    // Without a slash or dot at the end, which would make the system follow a link.
    let folder: PathBuf = folder.components().collect();
    match fs::symlink_metadata(&folder) {
        Ok(meta) if meta.is_dir() => {}
        Ok(meta) => {
            found.folder(if meta.is_symlink() {
                "the package's folder is a link: give the folder itself"
            } else {
                "a package is a folder, and this isn't one"
            });
            return Err(found.done().unwrap_err());
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            found.folder("there is no such folder");
            return Err(found.done().unwrap_err());
        }
        Err(err) => return Err(Refused::unreadable(None, &err)),
    }

    let mut files = Vec::new();
    let mut folders = 0;
    let mut left = vec![(folder, String::new())];
    'folders: while let Some((folder, path)) = left.pop() {
        folders += 1;
        if folders > MOST_FOLDERS {
            found.folder(format!("the package has more than {MOST_FOLDERS} folders"));
            break;
        }
        let unreadable =
            |err: io::Error| Refused::unreadable((!path.is_empty()).then_some(path.as_str()), &err);
        for entry in fs::read_dir(&folder).map_err(unreadable)? {
            let entry = entry.map_err(unreadable)?;
            let name = entry.file_name();
            let shown = join(&path, &name.to_string_lossy());
            let kind = entry.file_type().map_err(unreadable)?;
            if kind.is_symlink() {
                found.file(&shown, "is a link, and a package may have none");
            } else if kind.is_dir() {
                if name.to_str().is_none() || shown.chars().count() > MOST_PATH_CHARS {
                    found.file(&shown, "is a folder whose path a package can't have");
                } else {
                    left.push((entry.path(), shown));
                }
            } else {
                if files.len() == MOST_FILES {
                    found.folder(format!("the package has more than {MOST_FILES} files"));
                    break 'folders;
                }
                if !kind.is_file() {
                    found.file(&shown, "isn't an ordinary file");
                } else if name.to_str().is_none() {
                    found.file(&shown, "has a name that isn't Unicode text");
                } else if let Some(problem) = path_problem(&shown) {
                    found.file(&shown, format!("can't be in a package: {problem}"));
                }
                files.push(shown);
            }
        }
    }
    found.done()?;
    files.sort_unstable();
    Ok(files)
}

fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.into()
    } else {
        format!("{folder}/{name}")
    }
}

/// Reads one file that [`list`] gave, as text with plain line endings. None when it was refused,
/// with the reason in `found`.
pub(crate) fn read(
    folder: &Path,
    path: &str,
    endings: LineEndings,
    found: &mut Findings,
) -> Result<Option<String>, Refused> {
    let most = if path == MANIFEST_FILE || path == LICENSES_FILE {
        MOST_INDEX_BYTES
    } else {
        MOST_PART_BYTES
    };
    // CRLF can take up to twice the room, and doesn't count.
    let bytes = read_at_most(&folder.join(path), 2 * most)
        .map_err(|err| Refused::unreadable(Some(path), &err))?;
    let text = bytes.map(String::from_utf8);
    let text = match text {
        Some(Ok(text)) => text,
        Some(Err(err)) => {
            let line = err.as_bytes()[..err.utf8_error().valid_up_to()]
                .iter()
                .filter(|&&b| b == b'\n')
                .count();
            found.line(path, 1 + line, "isn't UTF-8 text");
            return Ok(None);
        }
        None => {
            found.file(path, too_big(most));
            return Ok(None);
        }
    };
    let Some(text) = plain_lines(path, text, endings, found) else {
        return Ok(None);
    };
    if text.len() > most {
        found.file(path, too_big(most));
        return Ok(None);
    }
    Ok(Some(text))
}

fn too_big(most: usize) -> String {
    if most == MOST_PART_BYTES {
        format!("is over {most} bytes, which is more than any part's token limit allows")
    } else {
        format!("is over {most} bytes, the most it may have")
    }
}

/// The file's bytes, or none if there are more than `most`. Never waits: a pipe isn't opened.
fn read_at_most(path: &Path, most: usize) -> io::Result<Option<Vec<u8>>> {
    let not_a_file = || io::Error::other("it is no longer an ordinary file");
    // Looked at again, because it may have been swapped since the folder was listed.
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(not_a_file());
    }
    let file = File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(not_a_file());
    }
    let mut bytes = Vec::new();
    file.take(most as u64 + 1).read_to_end(&mut bytes)?;
    Ok((bytes.len() <= most).then_some(bytes))
}

fn plain_lines(
    path: &str,
    text: String,
    endings: LineEndings,
    found: &mut Findings,
) -> Option<String> {
    let first = text.find('\r');
    let Some(first) = first else {
        return Some(text);
    };
    if endings == LineEndings::Copy {
        let message = "has a carriage return, and an installed copy never does";
        found.line(path, line_at(&text, first), message);
        return None;
    }
    let plain = text.replace("\r\n", "\n");
    if let Some(at) = plain.find('\r') {
        // Every CRLF before it became one line feed, so its line is the same.
        let line = line_at(&plain, at);
        found.line(path, line, "has a carriage return that doesn't end a line");
        return None;
    }
    let bytes = text.as_bytes();
    let lone =
        (0..bytes.len()).find(|&at| bytes[at] == b'\n' && (at == 0 || bytes[at - 1] != b'\r'));
    if let Some(at) = lone {
        let message = "mixes Windows and plain line endings: use one kind in the whole file";
        found.line(path, line_at(&text, at), message);
        return None;
    }
    Some(plain)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(text: &str, endings: LineEndings) -> Result<String, String> {
        let mut found = Findings::default();
        plain_lines("a.md", text.into(), endings, &mut found)
            .ok_or_else(|| found.done().unwrap_err().to_string())
    }

    #[test]
    fn a_folder_with_only_crlf_reads_as_lf() {
        let read = |text| plain(text, LineEndings::Folder);
        assert_eq!(read("a\r\nb\r\n").unwrap(), "a\nb\n");
        assert_eq!(read("a\r\nb").unwrap(), "a\nb");
        assert_eq!(read("a\nb\n").unwrap(), "a\nb\n");
        assert_eq!(read("").unwrap(), "");
    }

    #[test]
    fn anything_else_with_a_carriage_return_is_refused_with_its_line() {
        for (text, line) in [
            ("a\r\nb\n", 2),
            ("\na\r\n", 1),
            ("a\r", 1),
            ("a\r\nb\rc\r\n", 2),
            ("a\r\r\n", 1),
            ("a\n\rb", 2),
        ] {
            let err = plain(text, LineEndings::Folder).unwrap_err();
            assert!(
                err.starts_with(&format!("a.md, line {line}: ")),
                "{text:?}: {err}"
            );
        }
    }

    #[test]
    fn a_copy_may_have_no_carriage_return_at_all() {
        assert!(plain("a\r\nb\r\n", LineEndings::Copy).is_err());
        assert_eq!(plain("a\nb\n", LineEndings::Copy).unwrap(), "a\nb\n");
    }
}
