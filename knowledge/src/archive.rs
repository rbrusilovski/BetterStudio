//! Reads a GitHub source archive (`.tar.gz`) entry by entry into memory. Nothing is unpacked to
//! disk, so no name or link in a crafted archive can reach a file, and every size has a limit.

use std::collections::BTreeMap;
use std::io::{self, Read};

use betterstudio_protocol::ids::escape_invisible;
use flate2::read::GzDecoder;

use crate::error::{Error, ErrorKind, Result};

/// The most an archive may be once decompressed. The creator docs, the largest, are about 63 MB.
const MAX_TOTAL: u64 = 512 * 1024 * 1024;
/// The most entries an archive may have. The creator docs have about 10,300.
const MAX_ENTRIES: usize = 200_000;
/// The largest file taken.
const MAX_FILE: u64 = 16 * 1024 * 1024;

/// Files by their path in the repository.
pub type Files = BTreeMap<String, Vec<u8>>;

/// A file's path as a message shows it. Anyone's file can be in an archive, and a message stands in
/// the terminal. A space is shown as `\u{20}`: a terminal can break a long line anywhere, and so no words
/// of a path can stand there like a line of ours.
pub(crate) fn shown(path: &str) -> String {
    let mut start: String = path.chars().take(LONGEST_SHOWN).collect();
    if start.len() < path.len() {
        start.push('…');
    }
    escape_invisible(&start).replace(' ', r"\u{20}")
}

/// The most of a path that a message shows, in characters. The longest today has 104.
const LONGEST_SHOWN: usize = 150;

/// Reads the files `wanted` says yes to. `folder` is the name of the one folder GitHub puts
/// everything in, `<repository>-<commit>`, which shows the archive is the commit asked for.
pub fn read(archive: impl Read, folder: &str, wanted: impl Fn(&str) -> bool) -> Result<Files> {
    read_within(archive, folder, wanted, MAX_TOTAL)
}

fn read_within(
    archive: impl Read,
    folder: &str,
    wanted: impl Fn(&str) -> bool,
    max_total: u64,
) -> Result<Files> {
    let bad = |what: &str| Error::new(ErrorKind::Download, format!("the archive {what}"));
    let broken = |err: io::Error| match err.kind() {
        io::ErrorKind::FileTooLarge => bad("is far larger than it should be"),
        _ => bad("is cut short or damaged"),
    };
    let mut archive = tar::Archive::new(Limited {
        inner: GzDecoder::new(archive),
        left: max_total,
    });
    let mut files = Files::new();
    for (n, entry) in archive.entries().map_err(broken)?.enumerate() {
        if n >= MAX_ENTRIES {
            return Err(bad("has far more entries than it should"));
        }
        let mut entry = entry.map_err(broken)?;
        let kind = entry.header().entry_type();
        if kind.is_pax_global_extensions() || kind.is_dir() {
            continue;
        }
        let path = String::from_utf8(entry.path_bytes().into_owned())
            .map_err(|_| bad("has a name that isn't text"))?;
        let path = match path.split_once('/') {
            Some((first, rest)) if first == folder => rest,
            _ => return Err(bad("isn't the commit that was asked for")),
        };
        let odd = |part: &str| matches!(part, "" | "." | "..") || part.contains(['\\', '\0', ':']);
        if !wanted(path) {
            continue;
        }
        let at = |what: &str| bad(&format!("{what} ({})", shown(path)));
        if path.split('/').any(odd) {
            return Err(bad("has a name that could point somewhere else"));
        }
        if !kind.is_file() {
            return Err(at("has a link where a file should be"));
        }
        if entry.size() > MAX_FILE {
            return Err(at("has a file that is too large"));
        }
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).map_err(broken)?;
        if files.insert(path.to_string(), bytes).is_some() {
            return Err(at("has the same file twice"));
        }
    }
    // Read to the end, so the checksum at the end of the gzip is checked too.
    io::copy(&mut archive.into_inner(), &mut io::sink()).map_err(broken)?;
    Ok(files)
}

/// Fails once more than `left` bytes have been read.
struct Limited<R> {
    inner: R,
    left: u64,
}

impl<R: Read> Read for Limited<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.left = self
            .left
            .checked_sub(n as u64)
            .ok_or_else(|| io::Error::from(io::ErrorKind::FileTooLarge))?;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{gzip, tar_gz, tar_with};
    use tar::EntryType;

    fn read_all(archive: &[u8]) -> Result<Files> {
        read(archive, "docs-c0", |path| path.ends_with(".md"))
    }

    #[test]
    fn only_wanted_files_are_read() {
        let archive = tar_gz(
            "docs-c0",
            &[("a.md", "one"), ("b/c.md", "two"), ("d.png", "x")],
        );
        let files = read_all(&archive).unwrap();
        assert_eq!(files.keys().collect::<Vec<_>>(), ["a.md", "b/c.md"]);
        assert_eq!(files["b/c.md"], b"two");
    }

    /// These go to the terminal.
    #[test]
    fn a_path_in_a_message_is_harmless() {
        let path = "a\u{1b}[2J\nBetterStudio measured.md";
        let name = format!("docs-c0/{path}");
        // A link, and the same file twice.
        let link = gzip(&tar_with(&[(&name, EntryType::Symlink, "x")]));
        for archive in [link, tar_gz("docs-c0", &[(path, "x"), (path, "x")])] {
            let said = read_all(&archive).unwrap_err().to_string();
            assert!(!said.contains(char::is_control), "{said:?}");
            assert!(said.contains("measured"), "{said}");
        }
        assert!(shown(&"x".repeat(3_000)).len() < 200);
    }

    #[test]
    fn a_crafted_or_damaged_archive_is_refused() {
        let entry = |name: &str, kind: EntryType| gzip(&tar_with(&[(name, kind, "x")]));
        let whole = tar_gz("docs-c0", &[("a.md", &"words ".repeat(4000))]);
        let mut flipped = whole.clone();
        let crc = flipped.len() - 6;
        flipped[crc] ^= 1;
        for (what, archive, says) in [
            (
                "up",
                entry("docs-c0/../../a.md", EntryType::Regular),
                "somewhere else",
            ),
            (
                "absolute",
                entry("/docs-c0/a.md", EntryType::Regular),
                "asked for",
            ),
            (
                "other commit",
                entry("docs-c1/a.md", EntryType::Regular),
                "asked for",
            ),
            (
                "backslash",
                entry("docs-c0/..\\a.md", EntryType::Regular),
                "somewhere else",
            ),
            (
                "drive",
                entry("docs-c0/C:a.md", EntryType::Regular),
                "somewhere else",
            ),
            ("symlink", entry("docs-c0/a.md", EntryType::Symlink), "link"),
            ("hard link", entry("docs-c0/a.md", EntryType::Link), "link"),
            (
                "twice",
                tar_gz("docs-c0", &[("a.md", "1"), ("a.md", "2")]),
                "twice",
            ),
            ("cut short", whole[..whole.len() / 2].to_vec(), "cut short"),
            (
                "cut at the checksum",
                whole[..whole.len() - 4].to_vec(),
                "cut short",
            ),
            ("changed", flipped, "cut short or damaged"),
            ("not an archive", b"<html>".to_vec(), "cut short or damaged"),
        ] {
            let err = read_all(&archive).unwrap_err();
            assert_eq!(err.kind, ErrorKind::Download, "{what}");
            assert!(err.message.contains(says), "{what}: {err}");
        }
    }

    #[test]
    fn an_archive_that_swells_is_stopped() {
        // 8 MB of zeros packs into a few kilobytes. It is in a file nobody wants, so only the
        // limit on the whole archive can stop it.
        let archive = tar_gz("docs-c0", &[("big.png", &"\0".repeat(8 << 20))]);
        assert!(archive.len() < 64 * 1024);
        let err = read_within(&archive[..], "docs-c0", |_| false, 1 << 20).unwrap_err();
        assert!(err.message.contains("larger"), "{err}");
    }

    #[test]
    fn a_file_that_is_too_large_is_refused() {
        let big = "x".repeat(MAX_FILE as usize + 1);
        let err = read_all(&tar_gz("docs-c0", &[("a.md", &big)])).unwrap_err();
        assert!(err.message.contains("too large"), "{err}");
    }
}
