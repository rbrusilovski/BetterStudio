//! Reading a package's files, without following a link or reading past a limit.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use betterstudio_protocol::digest::sha256_hex;

use crate::finding::{Finding, Findings, Reason, Refused};
use crate::forms::path_problem;
use crate::text::line_at;
use crate::tree::Document;
use crate::{LICENSES_FILE, MANIFEST_FILE};

/// The most files in a package.
///
/// This and every other limit that a read checks may go up and never down. A version that a lock
/// file already names must stay readable, or its project loses the skill. What a new version must
/// keep to, such as the token limits, is in [`Package::check`](crate::Package::check) instead, and
/// can change.
pub const MOST_FILES: usize = 100;
/// The largest file, in bytes, with plain line endings. It must never go down, and isn't worked out
/// from the token limits, which can. A part at its token limit has at most 7,500 bytes today.
pub const MOST_FILE_BYTES: usize = 64 * 1024;
/// The most folders looked into. Empty ones are ignored, so without this a package could hold any
/// number of them. It must never go down.
const MOST_FOLDERS: usize = 1000;

/// How line endings are read (0019 rule 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LineEndings {
    /// A folder that Git may have checked out on Windows: CRLF is read as LF.
    Folder,
    /// An installed copy: every byte counts, and it has only LF.
    Copy,
}

/// The package's folder, without a slash or dot at the end, which would make the system follow a
/// link. Refuses a link, and what isn't a folder.
pub(crate) fn package_folder(folder: &Path) -> Result<PathBuf, Refused> {
    let mut found = Findings::default();
    let folder: PathBuf = folder.components().collect();
    match fs::symlink_metadata(&folder) {
        Ok(meta) if meta.is_dir() => return Ok(folder),
        Ok(meta) if meta.is_symlink() => {
            found.folder("the package's folder is a link: give the folder itself");
        }
        Ok(_) => found.folder("a package is a folder, and this isn't one"),
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            found.folder("there is no such folder");
        }
        Err(err) => return Err(Refused::unreadable(None, &err)),
    }
    Err(found.done().unwrap_err())
}

/// Refuses a package that says it was made for a newer BetterStudio. It comes before everything
/// else, because what we would call broken may be right in the newer format. A file that can't be
/// read or parsed says nothing here.
pub(crate) fn refuse_newer(folder: &Path) -> Result<(), Refused> {
    type Parse = fn(&'static str, &str) -> Result<Document, Refused>;
    let files: [(_, Parse); 2] = [
        (MANIFEST_FILE, Document::from_toml),
        (LICENSES_FILE, Document::from_json),
    ];
    for (file, parse) in files {
        let Ok(Some(bytes)) = read_at_most(&folder.join(file), 2 * MOST_FILE_BYTES) else {
            continue;
        };
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        let text = text.replace("\r\n", "\n");
        if text.len() <= MOST_FILE_BYTES
            && let Ok(document) = parse(file, &text)
            && let Err(refused) = document.open(&mut Findings::default())
            && refused.reason == Reason::NewerFormat
        {
            return Err(refused);
        }
    }
    Ok(())
}

/// The paths of the files in `folder`, sorted. Refuses it if one can't be in a package.
pub(crate) fn list(folder: &Path) -> Result<Vec<String>, Refused> {
    let files = files_in(folder, MOST_FILES)?;

    let mut found = Findings::default();
    let mut paths = Vec::new();
    for (nth, (bytes, kind)) in files.into_iter().enumerate() {
        let path = String::from_utf8(bytes);
        let form = match &path {
            Ok(path) => path_problem(path),
            Err(_) => Some("its name isn't Unicode text"),
        };
        let problem = match (kind, form) {
            (Kind::Link, _) => "is a link, and a package may have none".to_owned(),
            (Kind::Other, _) => "isn't an ordinary file".to_owned(),
            (Kind::File, Some(problem)) => format!("can't be in a package: {problem}"),
            (Kind::File, None) => {
                paths.extend(path);
                continue;
            }
        };
        found.add(about(1 + nth, path.as_deref().ok(), problem));
    }
    found.done()?;
    Ok(paths)
}

/// Something about the folder's file number `nth`. Its name is given only when a package may have
/// it.
fn about(nth: usize, path: Option<&str>, message: String) -> Finding {
    match path {
        Some(path) if path_problem(path).is_none() => Finding {
            message,
            ..Finding::file(path)
        },
        path => Finding {
            nth: Some(nth),
            message: match path {
                Some(path) => format!("{message} ({})", shape(path)),
                None => message,
            },
            ..Finding::default()
        },
    }
}

/// The most files looked at in a copy that isn't what it was. More than a package may have, so that
/// a file too many can still be named.
const MOST_FILES_COMPARED: usize = 10 * MOST_FILES;

/// Says which files of an installed copy aren't what they were: changed, missing or added. `list` is
/// the copy's [`Package::checksum_list`](crate::Package::checksum_list), which the caller has
/// checked.
pub fn changed_files(folder: &Path, list: &str) -> Result<(), Refused> {
    let folder = &package_folder(folder)?;
    let mut expected: BTreeMap<&str, &str> = (list.lines())
        .filter_map(|line| line.split_once("  "))
        .map(|(sha256, path)| (path, sha256))
        .collect();
    let mut found = Findings::default();
    let files = files_in(folder, MOST_FILES_COMPARED)?;
    // First, so that many added files can't crowd them out.
    for path in expected.keys() {
        if !files.iter().any(|(bytes, _)| bytes == path.as_bytes()) {
            found.file(path, "is missing");
        }
    }
    for (nth, (bytes, kind)) in files.into_iter().enumerate() {
        let path = str::from_utf8(&bytes).ok();
        let problem = match (kind, path.and_then(|path| expected.remove_entry(path))) {
            (_, None) => "was added",
            (Kind::Link | Kind::Other, Some(_)) => "was replaced by something else",
            (Kind::File, Some((path, sha256))) => {
                let bytes = read_at_most(&folder.join(path), 2 * MOST_FILE_BYTES)
                    .map_err(|err| Refused::unreadable(Some(path), &err))?;
                if bytes.is_some_and(|bytes| sha256_hex(&bytes) == sha256) {
                    continue;
                }
                "was changed"
            }
        };
        found.add(about(1 + nth, path, problem.into()));
    }
    found.done()
}

/// What helps to find a path in the folder without repeating it: how long it is, and the first
/// character that no path may have.
fn shape(path: &str) -> String {
    let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "-_./".contains(c);
    let long = path.chars().count();
    match path.chars().enumerate().find(|&(_, c)| !allowed(c)) {
        Some((at, c)) => format!(
            "the path has {long} characters, and number {} is U+{:04X}",
            1 + at,
            u32::from(c)
        ),
        None => format!("the path has {long} characters"),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    File,
    Link,
    Other,
}

/// Everything in the folder and below that isn't a folder, with the bytes of its path. Folders are
/// only looked through, whatever they are called: an empty one is nothing. They are in the order the
/// checksum list has: by the bytes of the whole path.
fn files_in(folder: &Path, most: usize) -> Result<Vec<(Vec<u8>, Kind)>, Refused> {
    let too_many = |what: String| {
        let mut found = Findings::default();
        found.folder(format!("the package has more than {what}"));
        found.done().unwrap_err()
    };
    let mut files = Vec::new();
    let mut folders = 0;
    let mut left = vec![(folder.to_owned(), Vec::new())];
    while let Some((folder, path)) = left.pop() {
        let unreadable = |err: io::Error| match &path[..] {
            [] => Refused::unreadable(None, &err),
            path => Refused::unreadable_folder(&shape(&String::from_utf8_lossy(path)), &err),
        };
        for entry in fs::read_dir(&folder).map_err(unreadable)? {
            let entry = entry.map_err(unreadable)?;
            let kind = entry.file_type().map_err(unreadable)?;
            let mut path = path.clone();
            if !path.is_empty() {
                path.push(b'/');
            }
            path.extend(entry.file_name().as_encoded_bytes());
            if kind.is_dir() {
                folders += 1;
                if folders > MOST_FOLDERS {
                    return Err(too_many(format!("{MOST_FOLDERS} folders")));
                }
                left.push((entry.path(), path));
                continue;
            }
            if files.len() == most {
                return Err(too_many(format!("{most} files")));
            }
            let kind = if kind.is_symlink() {
                Kind::Link
            } else if kind.is_file() {
                Kind::File
            } else {
                Kind::Other
            };
            files.push((path, kind));
        }
    }
    files.sort_unstable();
    Ok(files)
}

/// Reads one file that [`list`] gave, as text with plain line endings. None when it was refused,
/// with the reason in `found`.
pub(crate) fn read(
    folder: &Path,
    path: &str,
    endings: LineEndings,
    found: &mut Findings,
) -> Result<Option<String>, Refused> {
    // CRLF can take up to twice the room, and doesn't count.
    let bytes = read_at_most(&folder.join(path), 2 * MOST_FILE_BYTES)
        .map_err(|err| Refused::unreadable(Some(path), &err))?;
    Ok(text(path, bytes, endings, found))
}

/// The text in a file's bytes, with plain line endings. No bytes mean that there were too many.
pub(crate) fn text(
    path: &str,
    bytes: Option<Vec<u8>>,
    endings: LineEndings,
    found: &mut Findings,
) -> Option<String> {
    let text = bytes.map(String::from_utf8);
    let text = match text {
        Some(Ok(text)) => text,
        Some(Err(err)) => {
            let line = err.as_bytes()[..err.utf8_error().valid_up_to()]
                .iter()
                .filter(|&&b| b == b'\n')
                .count();
            found.line(path, 1 + line, "isn't UTF-8 text");
            return None;
        }
        None => {
            found.file(path, too_big());
            return None;
        }
    };
    let text = plain_lines(path, text, endings, found)?;
    if text.len() > MOST_FILE_BYTES {
        found.file(path, too_big());
        return None;
    }
    Some(text)
}

fn too_big() -> String {
    format!("is over {MOST_FILE_BYTES} bytes, the most a file may have")
}

/// The file's bytes, or none if there are more than `most`. Refuses anything but an ordinary file,
/// a link included, also when it was swapped for one since the folder was listed.
pub fn read_at_most(path: &Path, most: usize) -> io::Result<Option<Vec<u8>>> {
    let not_a_file = || io::Error::other("it isn't an ordinary file");
    // Asked before opening too, because opening a device can already do something.
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(not_a_file());
    }
    let file = open(path)?;
    if !file.metadata()?.is_file() {
        return Err(not_a_file());
    }
    let mut bytes = Vec::new();
    file.take(most as u64 + 1).read_to_end(&mut bytes)?;
    Ok((bytes.len() <= most).then_some(bytes))
}

/// Opens a file without following a link in its last part, and without waiting. A plain opening of
/// a pipe waits until someone writes to it, which may be never.
fn open(path: &Path) -> io::Result<File> {
    let mut options = File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use rustix::fs::OFlags;
        use std::os::unix::fs::OpenOptionsExt;
        let flags = OFlags::NONBLOCK | OFlags::NOFOLLOW;
        options.custom_flags(flags.bits().cast_signed());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Windows has no pipes in a folder, only links to follow.
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    options.open(path)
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
            assert!(err.contains(&format!(", line {line}: ")), "{text:?}: {err}");
        }
    }

    #[test]
    fn a_copy_may_have_no_carriage_return_at_all() {
        assert!(plain("a\r\nb\r\n", LineEndings::Copy).is_err());
        assert_eq!(plain("a\nb\n", LineEndings::Copy).unwrap(), "a\nb\n");
    }

    /// A swap can't be timed in a test, so each step is tried by itself.
    #[cfg(unix)]
    #[test]
    fn opening_never_waits_or_follows_a_link() {
        let dir = tempfile::tempdir().unwrap();
        let (pipe, link) = (dir.path().join("pipe"), dir.path().join("link"));
        let made = std::process::Command::new("mkfifo").arg(&pipe).status();
        assert!(made.unwrap().success());
        std::os::unix::fs::symlink("elsewhere", &link).unwrap();
        fs::write(dir.path().join("elsewhere"), "text").unwrap();

        // Nobody writes to the pipe, so an ordinary opening would never come back.
        let (done, opened) = std::sync::mpsc::channel();
        std::thread::spawn({
            let pipe = pipe.clone();
            move || done.send(open(&pipe).map(|file| file.metadata().unwrap().is_file()))
        });
        let opened = opened.recv_timeout(std::time::Duration::from_secs(20));
        assert!(!opened.expect("it still waits").unwrap());
        assert!(open(&link).is_err());
        assert!(read_at_most(&pipe, 10).is_err());
        assert!(read_at_most(&link, 10).is_err());
        let read = |most| read_at_most(&dir.path().join("elsewhere"), most).unwrap();
        assert_eq!(read(4).unwrap(), b"text");
        assert_eq!(read(3), None);
    }
}
