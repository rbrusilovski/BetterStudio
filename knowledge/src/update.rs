//! Using a fetched snapshot, throwing it away, and going back to the one before it (roadmap 2G).
//!
//! Only a person's command calls these. Each looks at all of the copy again at the moment it is put
//! in use: it may have waited for weeks, on a disk that others write to, while BetterStudio itself
//! was updated.

use std::fs;

use crate::compare::compare;
use crate::error::{Error, ErrorKind, Result};
use crate::place::{Place, Spare, no_snapshot};
use crate::search::Findings;
use crate::sources::Sources;
use crate::store::{Manifest, NOTICES, REVISION, Snapshot, Standing, unreadable};
use crate::terms::refused_since;
use crate::worse::{Judged, judge};

/// What became of the copy that was in use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Left {
    /// It is the one before, after an update.
    IsBefore,
    /// It waits, after going back.
    Waits,
    /// It waits, after going back, in place of an update that couldn't be used.
    WaitsInstead,
    /// It was deleted after going back, because something newer waits.
    Deleted,
    /// It was damaged, and so deleted.
    WasDamaged,
}

/// What putting another copy in use did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Switched {
    /// The copy that is in use now.
    pub now: Manifest,
    /// What became of the one that was.
    pub left: Left,
    /// Why nobody can go back to the one that was, when an update is used and that is so.
    pub no_way_back: Option<String>,
    /// Whether the update was compared with the copy that was in use, and passed. False when that one
    /// couldn't answer, and after going back.
    pub compared: bool,
    /// Whether what isn't kept is gone from the disk. One still open on Windows is deleted later.
    pub old_one_deleted: bool,
}

/// Puts the update that waits in use, unless it makes answers worse ([`crate::worse`]). `accepted`
/// is what decision 0016 accepts today, and what an update may lose: the sources this build pins.
pub fn use_update(place: &Place, accepted: &Sources) -> Result<Switched> {
    switch(place, accepted, Spare::Waiting)
}

/// Puts the copy from before the last update back in use, exactly as it was. The one in use then
/// waits, unless something newer does.
pub fn go_back(place: &Place, accepted: &Sources) -> Result<Switched> {
    switch(place, accepted, Spare::Before)
}

/// Deletes the update that waits, damaged or not. Returns whether nothing of it is left on disk.
pub fn throw_away(place: &Place) -> Result<bool> {
    let change = place.change()?;
    place.check_names()?;
    // It is closed again before it is deleted: Windows deletes no file that is open.
    let waits = match place.open_spare(Spare::Waiting) {
        Ok(copy) => copy.is_some(),
        Err(err) if err.kind == ErrorKind::Damaged => true,
        Err(err) => return Err(err),
    };
    if !waits {
        return Err(not_there(place, Spare::Waiting));
    }
    change.delete_spare(Spare::Waiting)
}

/// There is no such copy, or none at all.
fn not_there(place: &Place, which: Spare) -> Error {
    match place.current() {
        Ok(None) => no_snapshot(),
        _ => nothing(which),
    }
}

/// There is no such copy.
pub fn nothing(which: Spare) -> Error {
    let message = match which {
        Spare::Waiting => {
            "no update is waiting on this computer. `betterstudio knowledge fetch` gets one, if \
             there is something new"
        }
        Spare::Before => {
            "there is no earlier copy on this computer to go back to. Only the one from before the \
             last update is kept, going back uses it up, and a fetch by an older BetterStudio \
             deletes it"
        }
    };
    Error::new(ErrorKind::NoOther, message)
}

fn switch(place: &Place, accepted: &Sources, which: Spare) -> Result<Switched> {
    let change = place.change()?;
    place.check_names()?;
    let refused = |why: String| {
        let (what, next) = match which {
            Spare::Waiting => (
                "the update that waits wasn't used",
                "Run `betterstudio knowledge fetch` for a new one, or `betterstudio knowledge \
                 discard` to delete it",
            ),
            Spare::Before => (
                "BetterStudio can't go back to the earlier copy",
                "`betterstudio knowledge fetch` gets the copy that this BetterStudio expects",
            ),
        };
        Error::new(
            ErrorKind::Refused,
            format!("{what}: {why}. The copy in use wasn't changed. {next}"),
        )
    };
    let next = match place.open_spare(which) {
        Ok(None) => return Err(not_there(place, which)),
        Ok(Some(next)) => next,
        Err(err) if err.kind == ErrorKind::Damaged => {
            return Err(refused(err.why.unwrap_or(err.message)));
        }
        Err(err) => return Err(err),
    };
    if let Some(why) = unusable(place, accepted, &next)? {
        return Err(refused(why));
    }
    let was = match place.open_checked() {
        Ok(was) => Some(was),
        // Nobody could go back to it, so an earlier one that can still be read isn't given up.
        Err(err) if err.kind == ErrorKind::Damaged => None,
        Err(err) => return Err(err),
    };
    // Without a copy that answers, there are no answers that this one could make worse.
    let answers = |copy: &&Snapshot| copy.manifest().standing() != Standing::Wrong;
    let mut passed = None;
    if which == Spare::Waiting
        && let Some(was) = was.as_ref().filter(answers)
    {
        if let Some(why) = judged(accepted, was, &next)?.refusal() {
            return Err(worse(&why));
        }
        passed = Some(next.manifest().content_id.clone());
    }
    let no_way_back = match &was {
        Some(was) if which == Spare::Waiting => unusable(place, accepted, was)?,
        _ => None,
    };
    // One that can't be used is no reason to give up a copy that can.
    let newer_waits = which == Spare::Before
        && match place.open_spare(Spare::Waiting) {
            Ok(Some(newer)) => {
                unusable(place, accepted, &newer)?.is_none()
                    && judged(accepted, &next, &newer)?.refusal().is_none()
            }
            Ok(None) => false,
            Err(err) if err.kind == ErrorKind::Damaged => false,
            Err(err) => return Err(err),
        };
    // Windows deletes no file that is open.
    let now = next.manifest().clone();
    drop(next);
    let was = was.map(|was| was.manifest_sha256().to_string());
    let left = match which {
        _ if was.is_none() => Left::WasDamaged,
        Spare::Waiting => Left::IsBefore,
        Spare::Before if newer_waits => Left::Deleted,
        Spare::Before if change.has(Spare::Waiting)? => Left::WaitsInstead,
        Spare::Before => Left::Waits,
    };
    let compared = passed.is_some();
    let old_one_deleted = change.use_spare(which, was, newer_waits, passed)?;
    Ok(Switched {
        now,
        left,
        no_way_back,
        compared,
        old_one_deleted,
    })
}

/// How the answers of `new` compare with those of `old`.
fn judged(accepted: &Sources, old: &Snapshot, new: &Snapshot) -> Result<Judged> {
    let changes = compare(old, new, &Findings::ours())?;
    judge(old, new, &changes, &accepted.right_losses)
}

/// The update that waits makes answers worse.
fn worse(why: &str) -> Error {
    Error::new(
        ErrorKind::Refused,
        format!(
            "the update that waits wasn't used, because it makes answers worse: {why}. The copy in \
             use wasn't changed. `betterstudio knowledge changes --all` names everything that is \
             gone, and `betterstudio knowledge discard` deletes the update. No option uses it \
             anyway: tell Rik or Tay"
        ),
    )
}

/// Why a copy that isn't damaged still can't be put in use, if so.
pub fn unusable(place: &Place, accepted: &Sources, copy: &Snapshot) -> Result<Option<String>> {
    let manifest = copy.manifest();
    if manifest.revision != REVISION {
        return Ok(Some(
            "another version of BetterStudio made it, which reads the same files in another way"
                .into(),
        ));
    }
    if manifest.standing() == Standing::Wrong {
        return Ok(Some("it isn't what its commits give".into()));
    }
    if manifest.engine_data && place.engine_data_refused() {
        return Ok(Some(
            "it still has engine data, which this computer is set not to keep. Run `betterstudio \
             knowledge remove-engine-data` again"
                .into(),
        ));
    }
    no_longer_accepted(accepted, copy)
}

/// Why decision 0016, as `accepted` has it, doesn't take this copy any more, if so.
pub fn no_longer_accepted(accepted: &Sources, copy: &Snapshot) -> Result<Option<String>> {
    let mut read = copy
        .db()
        .prepare("SELECT source, path FROM record")
        .map_err(unreadable)?;
    let files: Vec<(String, String)> = read
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .and_then(Iterator::collect)
        .map_err(unreadable)?;
    let notices = fs::read_to_string(copy.folder().join(NOTICES))
        .map_err(|err| Error::io("read a copy's notices", &err))?;
    let why = refused_since(accepted, &copy.manifest().sources, &files, &notices);
    Ok(why.map(|why| format!("{why} (decision 0016)")))
}
