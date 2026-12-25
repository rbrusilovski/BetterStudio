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
    /// Whether the update was compared with the copy that was in use, or with the one before it when
    /// that one couldn't answer, and passed. False when no copy could, and after going back.
    pub compared: bool,
    /// Whether the update has engine data that was compared with nothing, because the copy it was
    /// compared with has none. Then this comparison doesn't make it count as checked.
    pub engine_data_not_compared: bool,
    /// Whether what isn't kept is gone from the disk. One still open on Windows is deleted later.
    pub old_one_deleted: bool,
}

/// Puts the update that waits in use, unless it makes answers worse ([`crate::worse`]). `accepted`
/// is what decision 0016 accepts today, and what an update may lose: the sources this build pins.
/// `comparing` is called when the comparison begins, which takes seconds.
pub fn use_update(
    place: &Place,
    accepted: &Sources,
    comparing: &mut dyn FnMut(),
) -> Result<Switched> {
    switch(place, accepted, Spare::Waiting, comparing)
}

/// Puts the copy from before the last update back in use, exactly as it was. The one in use then
/// waits, unless something newer does. `comparing` is as in [`use_update`]: something newer is
/// compared too.
pub fn go_back(place: &Place, accepted: &Sources, comparing: &mut dyn FnMut()) -> Result<Switched> {
    switch(place, accepted, Spare::Before, comparing)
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

fn switch(
    place: &Place,
    accepted: &Sources,
    which: Spare,
    comparing: &mut dyn FnMut(),
) -> Result<Switched> {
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
    // Without a copy that answers, there are no answers that this one could make worse. The one from
    // before still has some when the one in use is damaged.
    let mut compared = None;
    let mut engine_data_not_compared = false;
    if which == Spare::Waiting {
        let in_use = was.as_ref().filter(|copy| answers(copy));
        let before = match in_use {
            Some(_) => None,
            None => opened(place, Spare::Before)?.filter(answers),
        };
        if let Some(old) = in_use.or(before.as_ref()) {
            comparing();
            engine_data_not_compared = next.manifest().engine_data && !old.manifest().engine_data;
            compared = Some(judged(accepted, old, &next));
        }
    }
    let no_way_back = match &was {
        Some(was) if which == Spare::Waiting => unusable(place, accepted, was)?,
        _ => None,
    };
    // One that can't be used, or compared, is no reason to give up a copy that can.
    let mut newer_waits = false;
    if which == Spare::Before
        && let Ok(Some(newer)) = place.open_spare(Spare::Waiting)
        && let Ok(None) = unusable(place, accepted, &newer)
    {
        comparing();
        let judged = judged(accepted, &next, &newer);
        newer_waits = judged.is_ok_and(|judged| judged.refusal().is_none())
            && matches!(changed_since(place, Spare::Waiting, &newer), Ok(None));
    }
    // Comparing takes seconds, and others can write to the disk meanwhile. What isn't the same any
    // more doesn't go in use, and what is wrong with it now explains why comparing it failed. A swap
    // that was put back before this isn't noticed (README, "When an update is worse").
    if let Some(why) = changed_since(place, which, &next)? {
        return Err(refused(why));
    }
    let compared = compared.transpose()?;
    if let Some(why) = compared.as_ref().and_then(Judged::refusal) {
        return Err(worse(&why, was.is_some()));
    }
    let compared = compared.is_some();
    let passed = compared && !engine_data_not_compared;
    let passed = passed.then(|| next.manifest().content_id.clone());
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
    let old_one_deleted = change.use_spare(which, was, newer_waits, passed)?;
    Ok(Switched {
        now,
        left,
        no_way_back,
        compared,
        engine_data_not_compared,
        old_one_deleted,
    })
}

/// A copy that isn't in use, unless it is damaged.
fn opened(place: &Place, which: Spare) -> Result<Option<Snapshot>> {
    match place.open_spare(which) {
        Err(err) if err.kind == ErrorKind::Damaged => Ok(None),
        copy => copy,
    }
}

/// Why `copy`, which isn't in use, is no longer what it was when it was opened, if so.
fn changed_since(place: &Place, which: Spare, copy: &Snapshot) -> Result<Option<String>> {
    match place.open_spare(which) {
        Ok(Some(now)) if now.manifest_sha256() == copy.manifest_sha256() => Ok(None),
        Ok(_) => Ok(Some("another copy took its place meanwhile".into())),
        Err(err) if err.kind == ErrorKind::Damaged => Ok(Some(err.why.unwrap_or(err.message))),
        Err(err) => Err(err),
    }
}

/// Whether anything can be looked up in a copy that isn't damaged.
fn answers(copy: &Snapshot) -> bool {
    copy.manifest().standing() != Standing::Wrong && copy.manifest().symbols > 0
}

/// How the answers of `new` compare with those of `old`.
fn judged(accepted: &Sources, old: &Snapshot, new: &Snapshot) -> Result<Judged> {
    let changes = compare(old, new, &Findings::ours())?;
    judge(old, new, &changes, &accepted.right_losses)
}

/// The update that waits makes answers worse than the copy in use, or than the one before it when
/// that one is damaged. What to do goes first: the losses can be many.
fn worse(why: &str, in_use_is_whole: bool) -> Error {
    let first = if in_use_is_whole {
        "No option uses it anyway. The copy in use wasn't changed. `betterstudio knowledge changes \
         --all` names everything that is gone"
    } else {
        "The copy in use is damaged, so it was compared with the one from before, and `betterstudio \
         knowledge back` returns to that one. This command has no option that uses the update \
         anyway. `betterstudio knowledge fetch` replaces a damaged copy at once, with what this \
         BetterStudio pins"
    };
    Error::new(
        ErrorKind::Refused,
        format!(
            "the update that waits wasn't used, because it makes answers worse. Tell Rik or \
             Tay. {first}. `betterstudio knowledge discard` deletes the update. What is worse: {why}"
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
    if manifest.symbols == 0 {
        return Ok(Some("it doesn't have a single API name".into()));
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
