//! The list of the project's skills in its `AGENTS.md`, for agents that don't have BetterStudio's MCP
//! server.
//!
//! It is a block between two marker lines, and only what is between them is ever changed. A person
//! puts it there once (`betterstudio skills index --write`), and each change of the lock file
//! refreshes it.
//!
//! **The same lock file gives the same block on every computer,** because `AGENTS.md` is in Git. So
//! nothing about this computer is in it, not even whether a skill can be used. A BetterStudio that
//! can't make a line, because it is too old for that skill, leaves the block as it is.

use std::fs;
use std::io::{self, Read};

use betterstudio_protocol::OperationError;
use betterstudio_skill_package::{LOCK_FILE, LockFile, Origin, SkillId, read_at_most, tokens};

use crate::files;
use crate::problem::{failed, missing, refused};
use crate::store::Store;

/// The file the block is in, in the project's main folder.
pub const AGENTS_FILE: &str = "AGENTS.md";
/// The reason in `details` when `AGENTS.md` was written, or may have been, and what it says now isn't
/// known.
pub const INDEX_UNCONFIRMED: &str = "index_unconfirmed";
/// The most tokens the block may have.
const INDEX_TOKENS: usize = 1000;
/// Far more than an agent would read.
const MOST_BYTES: usize = 1024 * 1024;
/// How far a file that is too big for that is looked through for a list.
const MOST_SEARCHED: u64 = 64 * 1024 * 1024;

/// Every marker starts so. After it comes `start` or `end`.
const MARKER: &str = "<!-- betterstudio-skills:";
const START: &str = "<!-- betterstudio-skills:start v";
const END: &str = "<!-- betterstudio-skills:end";
/// The words of the block are fixed for this version of it: other words need another number.
const VERSION: u32 = 1;
const START_LINE: &str = "<!-- betterstudio-skills:start v1. Written by `betterstudio skills index \
                          --write`. Changes in here are lost. -->\n";
const END_LINE: &str = "<!-- betterstudio-skills:end -->\n";
/// Before the lines of the skills, and after them.
const HEAD: &str = "## BetterStudio skills

Tested instructions for one kind of job. When a job fits a line below, run `betterstudio skills use \
                    <id>` (without `--json`) before you start and follow the page it prints. When \
                    none fits, use none.

";
const FOOT: &str = "
`betterstudio skills list` says more, and shows the skills this project could add.
";
/// What there can be in place of a line for each skill, or after lines without `use_when`.
const NONE_YET: &str = "This project has none yet.";
const ONLY_IDS: &str = "`betterstudio skills list` says when to use each.";
/// In place of the `use_when` of a skill from a folder.
const ASK_LIST: &str = "ask `betterstudio skills list` when to use it.";
const ONLY_COUNT: [&str; 2] = ["There are ", ": `betterstudio skills list` names them."];

/// What writing the block did to `AGENTS.md`, or in a dry run would.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Indexed {
    /// The file before, if it was there.
    pub before: Option<Vec<u8>>,
    /// And after, as it was read back. The same bytes when nothing had to be changed.
    pub after: Vec<u8>,
}

/// Where the block is in the file.
struct Place {
    /// The text between the marker lines.
    from: usize,
    to: usize,
    /// How the file ends its lines, at the first marker.
    line_end: &'static str,
}

impl Store<'_> {
    /// The block with its markers, for the project's skills as they are.
    pub fn index(&self) -> Result<String, OperationError> {
        let (_, lock) = self.lock()?;
        Ok(format!("{START_LINE}{}{END_LINE}", self.inside(&lock)?))
    }

    /// Puts the block in the project's `AGENTS.md`, or brings the one there up to date. Makes the
    /// file if there is none.
    pub fn write_index(&self) -> Result<Indexed, OperationError> {
        let _turn = self.turn(false)?;
        let (_, lock) = self.lock()?;
        let inside = self.inside(&lock)?;
        let before = self.agents_file()?;
        let text = before.as_deref().unwrap_or_default();
        let after = match find(text)? {
            Some(place) => self.replaced(text, &place, &inside)?,
            None => added(text, &format!("{START_LINE}{inside}{END_LINE}")),
        };
        self.put(before, after, false)
    }

    /// Brings the block up to date with the lock file, if the project has one. Every error leaves
    /// `AGENTS.md` as it was, but for one with the reason [`INDEX_UNCONFIRMED`].
    ///
    /// `planned` is the lock file that a dry run would have written. Then nothing is changed.
    pub fn refresh_index(&self, planned: Option<&[u8]>) -> Result<Option<Indexed>, OperationError> {
        // Without a block there is nothing to do, and so nothing that can go wrong.
        if !self.has_index() {
            return Ok(None);
        }
        let _turn = self.turn(planned.is_some())?;
        let before = self.agents_file()?;
        let Some(before) = before else {
            return Ok(None);
        };
        let Some(place) = find(&before)? else {
            return Ok(None);
        };
        let lock = match planned {
            Some(bytes) => LockFile::parse(bytes)
                .map_err(|err| crate::problem::of("the project's skills can't be read", &err))?,
            // As it is now: another change may have come after ours.
            None => self.lock()?.1,
        };
        let after = self.replaced(&before, &place, &self.inside(&lock)?)?;
        self.put(Some(before), after, planned.is_some()).map(Some)
    }

    /// Whether the block isn't what the lock file says now.
    pub fn index_is_old(&self) -> bool {
        let lock = self.lock().ok().and_then(|(bytes, _)| bytes);
        let index = lock.map(|bytes| self.refresh_index(Some(&bytes)));
        matches!(index, Some(Ok(Some(index))) if index.before.as_ref() != Some(&index.after))
    }

    /// Whether the project's `AGENTS.md` has the block, also when it is a file that isn't changed
    /// here, such as a link. A file outside the project counts as one without. One that can't be read
    /// counts as one with it, because it may have it.
    pub fn has_index(&self) -> bool {
        let there = || -> io::Result<bool> {
            let path = self.project.join(AGENTS_FILE).canonicalize()?;
            if !path.starts_with(self.project.canonicalize()?) || !path.metadata()?.is_file() {
                return Ok(false);
            }
            let mut bytes = Vec::new();
            (fs::File::open(path)?.take(MOST_SEARCHED)).read_to_end(&mut bytes)?;
            Ok(String::from_utf8_lossy(&bytes).contains(MARKER))
        };
        there().unwrap_or_else(|err| err.kind() != io::ErrorKind::NotFound)
    }

    fn put(
        &self,
        before: Option<String>,
        after: String,
        dry_run: bool,
    ) -> Result<Indexed, OperationError> {
        if after.len() > MOST_BYTES {
            let message = format!(
                "{AGENTS_FILE} would be over {MOST_BYTES} bytes with the list of skills, so it was \
                 left as it is"
            );
            return Err(refused("index_file", message));
        }
        let (before, after) = (before.map(String::into_bytes), after.into_bytes());
        if before.as_ref() != Some(&after) && !dry_run {
            self.replace_file(AGENTS_FILE, "index", before.as_deref(), &after)?;
        }
        Ok(Indexed { before, after })
    }

    fn agents_file(&self) -> Result<Option<String>, OperationError> {
        let path = self.project.join(AGENTS_FILE);
        let unread = |err| failed(&format!("{AGENTS_FILE} couldn't be read"), &err);
        if !files::is_there(&path).map_err(unread)? {
            return Ok(None);
        }
        let left = |why: String| refused("index_file", format!("{why}, so it was left as it is"));
        // A link could lead out of the project.
        if !path.symlink_metadata().map_err(unread)?.is_file() {
            return Err(left(format!("{AGENTS_FILE} is a link or no file")));
        }
        let bytes = read_at_most(&path, MOST_BYTES).map_err(unread)?;
        let bytes =
            bytes.ok_or_else(|| left(format!("{AGENTS_FILE} is over {MOST_BYTES} bytes")))?;
        let text = String::from_utf8(bytes);
        let text = text.map_err(|_| left(format!("{AGENTS_FILE} isn't UTF-8 text")))?;
        Ok(Some(text))
    }

    /// What goes between the markers.
    fn inside(&self, lock: &LockFile) -> Result<String, OperationError> {
        let (mut full, mut short) = (String::new(), String::new());
        for (id, locked) in &lock.skills {
            let pin = &locked.current;
            let when = match pin.from {
                // The words of someone else's skill aren't shown to an agent whose person hasn't
                // approved it, and who has isn't the same on every computer.
                Origin::Folder => ASK_LIST,
                Origin::Betterstudio => match self.shelf.exact(id, pin) {
                    Some(package) => &package.manifest().use_when,
                    None => {
                        return Err(missing(
                            "index_line",
                            format!(
                                "the list of skills in {AGENTS_FILE} can't be made here: this \
                                 BetterStudio doesn't have `{id}` {} as {LOCK_FILE} names it. \
                                 Update BetterStudio, or make the list on the computer where that \
                                 skill was installed",
                                pin.version
                            ),
                        ));
                    }
                },
            };
            full += &format!("- `{id}`: {when}\n");
            short += &format!("- `{id}`\n");
        }
        let ids = format!("{short}\n{ONLY_IDS}\n");
        let count = lock.skills.len();
        let many = format!("{}{count}{}\n", ONLY_COUNT[0], ONLY_COUNT[1]);
        let lists = match count {
            0 => vec![format!("{NONE_YET}\n")],
            _ => vec![full, ids, many],
        };
        let mut texts = lists.iter().map(|list| format!("{HEAD}{list}{FOOT}"));
        // Counted as in a file with Windows line ends, which cost more. The block is the same in every
        // file, so it can't depend on those of this one.
        let fits = |text: &String| {
            let block = format!("{START_LINE}{text}{END_LINE}");
            tokens::count(&block.replace('\n', "\r\n")) <= INDEX_TOKENS
        };
        Ok(texts.find(fits).expect("a sentence fits"))
    }

    /// Puts `inside` between the markers, unless something is there that BetterStudio can't have
    /// written: a person's words, or a marker that ended up on the other side of them.
    fn replaced(&self, text: &str, place: &Place, inside: &str) -> Result<String, OperationError> {
        if !self.is_ours(&text[place.from..place.to]) {
            let message = format!(
                "{AGENTS_FILE} was left as it is, because between the two lines around the list of \
                 skills is something that this BetterStudio didn't write. Move what you want to \
                 keep out from between them, and delete the rest that is there"
            );
            return Err(refused("index_markers", message));
        }
        let inside = inside.replace('\n', place.line_end);
        let (before, after) = (&text[..place.from], &text[place.to..]);
        Ok(format!("{before}{inside}{after}"))
    }

    /// Whether every line between the markers is one that [`Store::inside`] can have written, now or
    /// for an earlier lock file: a released version is never taken away, so its `use_when` is still
    /// known. Blank lines don't matter: a formatter may add some.
    fn is_ours(&self, inside: &str) -> bool {
        let lines = || inside.lines().map(str::trim);
        let only_ids = lines().any(|line| line == ONLY_IDS);
        let of_a_skill = |line: &str| {
            let line = line.strip_prefix("- `");
            let Some((id, when)) = line.and_then(|line| line.split_once('`')) else {
                return false;
            };
            let Some(id) = SkillId::parse(id) else {
                return false;
            };
            match when.strip_prefix(": ") {
                None => when.is_empty() && only_ids,
                Some(when) => {
                    let when = when.trim();
                    let mut released = self.shelf.of(&id);
                    when == ASK_LIST || released.any(|p| p.manifest().use_when.trim() == when)
                }
            }
        };
        let count = |line: &str| {
            let line = line.strip_prefix(ONLY_COUNT[0]);
            let line = line.and_then(|line| line.strip_suffix(ONLY_COUNT[1]));
            line.is_some_and(|count| count.parse::<usize>().is_ok())
        };
        let fixed: Vec<_> = (HEAD.lines().chain(FOOT.lines()))
            .chain([NONE_YET, ONLY_IDS])
            .collect();
        lines().all(|line| fixed.contains(&line) || count(line) || of_a_skill(line))
    }
}

/// Finds the block. It must have one start and one end, each on a line of its own.
fn find(text: &str) -> Result<Option<Place>, OperationError> {
    let left = |why: &str| {
        refused(
            "index_markers",
            format!("{AGENTS_FILE} was left as it is, because {why}"),
        )
    };
    if !text.contains(MARKER) {
        return Ok(None);
    }
    let count = |marker| text.matches(marker).count();
    let (Some(start), Some(end)) = (text.find(START), text.find(END)) else {
        return Err(left(
            "one of the two lines around the list of skills is missing. Remove the other one, with \
             the list",
        ));
    };
    if [count(START), count(END), count(MARKER)] != [1, 1, 2] || end < start {
        return Err(left(
            "the lines around the list of skills are there more than once, or in the wrong order. \
             Leave one list",
        ));
    }
    let version = &text[start + START.len()..];
    let digits = version.find(|c: char| !c.is_ascii_digit()).unwrap_or(0);
    match version[..digits].parse::<u32>() {
        Ok(VERSION) => {}
        Ok(version) if version > VERSION => {
            return Err(left(
                "the list of skills was written by a newer BetterStudio. Update this one",
            ));
        }
        _ => return Err(left("the line before the list of skills was changed")),
    }
    // An editor may put a byte-order mark before the first line.
    let own_line =
        |at: usize| ["", "\u{feff}"].contains(&&text[..at]) || text[..at].ends_with('\n');
    let from = text[start..end].find('\n').map(|at| start + at + 1);
    let (Some(from), true, true) = (from, own_line(start), own_line(end)) else {
        return Err(left(
            "the lines around the list of skills aren't lines of their own",
        ));
    };
    let line_end = match text[..from].ends_with("\r\n") {
        true => "\r\n",
        false => "\n",
    };
    Ok(Some(Place {
        from,
        to: end,
        line_end,
    }))
}

/// The block after everything else, with a blank line between.
fn added(text: &str, block: &str) -> String {
    let line_end = match text.contains("\r\n") {
        true => "\r\n",
        false => "\n",
    };
    let block = block.replace('\n', line_end);
    let between = match text {
        // A byte-order mark is no text.
        _ if text.trim_start_matches('\u{feff}').is_empty() => String::new(),
        _ if text.ends_with('\n') => line_end.into(),
        _ => line_end.repeat(2),
    };
    format!("{text}{between}{block}")
}
