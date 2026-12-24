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

use betterstudio_protocol::OperationError;
use betterstudio_skill_package::{LOCK_FILE, LockFile, Origin, read_at_most, tokens};

use crate::files;
use crate::problem::{failed, missing, refused};
use crate::store::Store;

/// The file the block is in, in the project's main folder.
pub const AGENTS_FILE: &str = "AGENTS.md";
/// The most tokens the block may have.
pub const INDEX_TOKENS: usize = 1000;
/// Far more than an agent would read.
const MOST_BYTES: usize = 1024 * 1024;

/// Every marker starts so. After it comes `start` or `end`.
const MARKER: &str = "<!-- betterstudio-skills:";
const START: &str = "<!-- betterstudio-skills:start v";
const END: &str = "<!-- betterstudio-skills:end";
/// The words of the block are fixed for this version of it: other words need another number.
const VERSION: u32 = 1;
const START_LINE: &str = "<!-- betterstudio-skills:start v1. Written by `betterstudio skills index \
                          --write`. Changes in here are lost. -->\n";
const END_LINE: &str = "<!-- betterstudio-skills:end -->\n";
const HEAD: &str = "## BetterStudio skills

Tested instructions for one kind of job. When a job fits a line below, run `betterstudio skills use \
                    <id>` (without `--json`) before you start and follow the page it prints. When \
                    none fits, use none.

";
const FOOT: &str = "
`betterstudio skills list` says more, and shows the skills this project could add.
";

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
            Some(place) => replaced(text, &place, &inside),
            None => added(text, &format!("{START_LINE}{inside}{END_LINE}")),
        };
        self.put(before, after, false)
    }

    /// Brings the block up to date after a change of the lock file, if the project has one. Every
    /// error leaves `AGENTS.md` as it was, but for one with the reason `index_unconfirmed`.
    ///
    /// `planned` is the lock file that a dry run would have written. Then nothing is changed.
    pub fn refresh_index(&self, planned: Option<&[u8]>) -> Result<Option<Indexed>, OperationError> {
        let _turn = self.turn(planned.is_some())?;
        let Some(before) = self.agents_file()? else {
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
        let after = replaced(&before, &place, &self.inside(&lock)?);
        self.put(Some(before), after, planned.is_some()).map(Some)
    }

    fn put(
        &self,
        before: Option<String>,
        after: String,
        dry_run: bool,
    ) -> Result<Indexed, OperationError> {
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
                Origin::Folder => "ask `betterstudio skills list` when to use it.",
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
        let few = "This project has none yet.\n";
        let ids = format!("{short}\n`betterstudio skills list` says when to use each.\n");
        let count = lock.skills.len();
        let many = format!("There are {count}: `betterstudio skills list` names them.\n");
        let lists = match count {
            0 => vec![few.to_owned()],
            _ => vec![full, ids, many],
        };
        let mut texts = lists.iter().map(|list| format!("{HEAD}{list}{FOOT}"));
        let around = tokens::count(START_LINE) + tokens::count(END_LINE);
        let fits = |text: &String| tokens::count(text) + around <= INDEX_TOKENS;
        Ok(texts.find(fits).expect("a sentence fits"))
    }
}

/// Finds the block. It must have one start and one end, each on a line of its own.
fn find(text: &str) -> Result<Option<Place>, OperationError> {
    let left = |why: &str| {
        refused(
            "index_markers",
            format!("{why}, so {AGENTS_FILE} was left as it is"),
        )
    };
    if !text.contains(MARKER) {
        return Ok(None);
    }
    let count = |marker| text.matches(marker).count();
    let (Some(start), Some(end)) = (text.find(START), text.find(END)) else {
        return Err(left(
            "one of the two lines around the list of skills is missing. Remove the other one, then \
             run `betterstudio skills index --write`",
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
                "the list of skills was written by a newer BetterStudio: update this one",
            ));
        }
        _ => return Err(left("the line before the list of skills was changed")),
    }
    let own_line = |at: usize| at == 0 || text[..at].ends_with('\n');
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

fn replaced(text: &str, place: &Place, inside: &str) -> String {
    let inside = inside.replace('\n', place.line_end);
    format!("{}{inside}{}", &text[..place.from], &text[place.to..])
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
