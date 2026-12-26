//! `betterstudio knowledge` (roadmap 2D): this computer's copy of the sources decision 0016
//! accepts. These run in the CLI itself, not the daemon, so nothing an agent reaches through
//! BetterStudio's operations can start a download.

use std::collections::HashSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use betterstudio_knowledge::compare::{ChangedName, Changes, compare};
use betterstudio_knowledge::download::Curl;
use betterstudio_knowledge::error::{Error, ErrorKind};
use betterstudio_knowledge::fetch::{self, Fetched, Now, Removed};
use betterstudio_knowledge::leaks::{Contents, Index};
use betterstudio_knowledge::place::{Place, Spare};
use betterstudio_knowledge::search::Findings;
use betterstudio_knowledge::sources::Sources;
use betterstudio_knowledge::store::{
    MISSING_WITHOUT_ENGINE_DATA, Manifest, Snapshot, SnapshotSource, Standing,
};
use betterstudio_knowledge::update::{self, Left, Switched};
use betterstudio_knowledge::worse::{Count, Judged, judge};
use betterstudio_protocol::ErrorCode;
use betterstudio_protocol::ids::escape_invisible;
use betterstudio_sdk::frontdoor::reports::{
    KnowledgeAnswers, KnowledgeChanges, KnowledgeCommand, KnowledgeCount, KnowledgeDisagreement,
    KnowledgeLeak, KnowledgeLeaksReport, KnowledgeList, KnowledgeReport, KnowledgeSnapshot,
    KnowledgeSource,
};
use betterstudio_sdk::frontdoor::{FrontDoorError, exit};

use crate::args::{ChangesArgs, FetchArgs, LeaksArgs};
use crate::output::Output;
use crate::search::wrapped;

/// A knowledge problem as this CLI reports it.
fn front(err: &Error) -> FrontDoorError {
    // It can name a file or a repository of a copy that somebody changed.
    let message = escape_invisible(&err.message);
    match err.kind {
        ErrorKind::Place => FrontDoorError::invalid(message),
        // A person has to look before anything more is fetched.
        ErrorKind::TermsChanged => FrontDoorError {
            code: ErrorCode::ApprovalRequired,
            message,
            exit: exit::REFUSED,
            details: None,
        },
        ErrorKind::NoSnapshot
        | ErrorKind::Damaged
        | ErrorKind::NoOther
        | ErrorKind::Refused
        | ErrorKind::Busy
        | ErrorKind::Download
        | ErrorKind::Missing
        | ErrorKind::Unreadable
        | ErrorKind::Io => FrontDoorError::local(message),
    }
}

fn finish<T>(out: Output, done: Result<T, FrontDoorError>, show: impl FnOnce(T) -> u8) -> u8 {
    match done {
        Ok(value) => show(value),
        Err(err) => out.fail(&err),
    }
}

/// What a command shows.
struct Shown {
    place: Place,
    in_use: Option<Manifest>,
    waiting: Option<Manifest>,
    before: Option<Manifest>,
    changes: Option<KnowledgeChanges>,
    /// `changes` as a person reads it.
    changes_text: Vec<String>,
    notes: Vec<String>,
}

impl Shown {
    fn new(place: Place, in_use: Option<Manifest>, notes: Vec<String>) -> Self {
        Self {
            place,
            in_use,
            waiting: None,
            before: None,
            changes: None,
            changes_text: Vec::new(),
            notes,
        }
    }
}

type Known<T> = betterstudio_knowledge::error::Result<T>;

/// `knowledge status`.
pub fn status(out: Output) -> u8 {
    let look = || {
        let place = Place::of_this_user()?;
        let snapshot = place.open_checked().or_else(|err| {
            // Why it can't be opened, when the names are the reason.
            place.check_names()?;
            Err(err)
        })?;
        let mut notes = vec!["Checked: nothing in the one in use is damaged.".to_string()];
        let manifest = snapshot.manifest().clone();
        let mut others = Vec::new();
        let waiting = spare(&place, Spare::Waiting, &mut others)?;
        let before = spare(&place, Spare::Before, &mut others)?;
        match manifest.standing() {
            Standing::Expected => {}
            Standing::OutOfDate => {
                let mut note = "The one in use is out of date: this BetterStudio pins other \
                                commits or reads them in another way."
                    .to_string();
                if waiting.is_none() {
                    note += " Run `betterstudio knowledge fetch` in a terminal.";
                }
                notes.push(note);
            }
            Standing::Wrong => notes.push(
                "The one in use isn't what its commits give, so nothing can be looked up in it. Run \
                 `betterstudio knowledge fetch` in a terminal."
                    .into(),
            ),
        }
        if let Err(err) = place.check_names() {
            notes.push(err.message);
        }
        if manifest.engine_data && place.engine_data_refused() {
            notes.push(
                "It still has engine data, because removing that was cut off. Run `betterstudio \
                 knowledge remove-engine-data` again."
                    .into(),
            );
        }
        notes.extend(not_accepted(&snapshot)?);
        if !manifest.engine_data {
            notes.extend(added_by_a_person(&place)?);
        }
        notes.extend(others);
        let mut shown = Shown::new(place, Some(manifest), notes);
        (shown.waiting, shown.before) = (waiting, before);
        Ok(shown)
    };
    finish(out, look().map_err(|err| front(&err)), |shown| {
        show(out, KnowledgeCommand::Status, shown)
    })
}

/// What to say when decision 0016 doesn't take the copy in use any more.
fn not_accepted(in_use: &Snapshot) -> Known<Option<String>> {
    let why = update::no_longer_accepted(&Sources::pinned(), in_use)?;
    Ok(why.map(|why| {
        format!(
            "BetterStudio doesn't accept the copy in use any more, though it still answers: {why}. \
             Use a newer one: `betterstudio knowledge fetch`, then `betterstudio knowledge use`."
        )
    }))
}

/// A copy that isn't in use, if there is one, and in `notes` what to do with it or why nothing can
/// be done.
fn spare(place: &Place, which: Spare, notes: &mut Vec<String>) -> Known<Option<Manifest>> {
    let copy = match place.open_spare(which) {
        Ok(None) => return Ok(None),
        Ok(Some(copy)) => copy,
        Err(err) if err.kind == ErrorKind::Damaged => {
            let why = escape_invisible(&err.why.unwrap_or(err.message));
            notes.push(match which {
                Spare::Waiting => format!(
                    "The update that waits can't be used: {why}. `betterstudio knowledge fetch` \
                     gets a new one."
                ),
                Spare::Before => {
                    format!("Nobody can go back to the copy from before the last update: {why}.")
                }
            });
            return Ok(None);
        }
        Err(err) => return Err(err),
    };
    notes.push(what_to_do(place, which, &copy)?);
    Ok(Some(copy.manifest().clone()))
}

fn what_to_do(place: &Place, which: Spare, copy: &Snapshot) -> Known<String> {
    let why = update::unusable(place, &Sources::pinned(), copy)?;
    Ok(match (which, why) {
        (Spare::Waiting, None) => WAITS.into(),
        (Spare::Waiting, Some(why)) => format!(
            "The update that waits can't be used: {why}. `betterstudio knowledge discard` deletes \
             it, and `betterstudio knowledge fetch` gets another."
        ),
        (Spare::Before, None) => {
            "`betterstudio knowledge back` returns to the copy from before the last update.".into()
        }
        (Spare::Before, Some(why)) => {
            format!("Nobody can go back to the copy from before the last update: {why}.")
        }
    })
}

const WAITS: &str = "\
An update waits, and no answer comes from it yet.
  betterstudio knowledge changes --all  shows every name and page it changes
  betterstudio knowledge use            uses it, unless it is worse by the rule
  betterstudio knowledge discard        deletes it";
const WORSE: &str = "\
The update that waits makes answers worse, so `betterstudio knowledge use` refuses it, and no option \
changes that. Tell Rik or Tay.
  betterstudio knowledge changes --all  shows every name and page it changes
  betterstudio knowledge discard        deletes it";
const COMPARING: &str = "asking both copies the same questions. This takes a few seconds";
const COMPARING_NEWER: &str = "a newer update waits, so asking it the same questions as the copy \
     from before. This takes a few seconds";
const STILL_OPEN: &str = "A copy that isn't kept any more is still open in another program. The \
     next of these commands that changes something deletes it.";

/// `knowledge changes`.
pub fn changes(out: Output, args: &ChangesArgs) -> u8 {
    let look = || {
        let place = Place::of_this_user()?;
        let mut shown = Shown::new(place, None, Vec::new());
        shown.compare(&mut || out.note(COMPARING), args.all)?;
        Ok(shown)
    };
    finish(out, look().map_err(|err| front(&err)), |shown| {
        show(out, KnowledgeCommand::Changes, shown)
    })
}

impl Shown {
    /// Adds what the update that waits would change, and what to do with it. `comparing` is called
    /// when the comparison begins, which takes seconds.
    fn compare(&mut self, comparing: &mut dyn FnMut(), all: bool) -> Known<()> {
        self.place.check_names()?;
        let in_use = self.place.open_checked()?;
        let waiting = self
            .place
            .open_spare(Spare::Waiting)
            .map_err(cant_compare)?;
        let Some(waiting) = waiting else {
            return Err(update::nothing(Spare::Waiting));
        };
        comparing();
        let done = self.add_changes(&in_use, &waiting, all);
        // Nothing holds the copies still meanwhile. Whatever came out, it is about copies that are no
        // longer what they were when another command switched them or took one away.
        match self.place.open_spare(Spare::Waiting) {
            Ok(Some(now)) if now.manifest() == waiting.manifest() => {
                if self.place.open()?.manifest() == in_use.manifest() {
                    return done;
                }
                Err(Error::new(
                    ErrorKind::NoOther,
                    "another command put another copy in use meanwhile. Run `betterstudio \
                     knowledge changes` to compare the update with that one",
                ))
            }
            Ok(_) => Err(Error::new(
                ErrorKind::NoOther,
                "the update that waited isn't there any more: another command used it, deleted it, \
                 fetched a new one or went back meanwhile",
            )),
            Err(err) => Err(cant_compare(err)),
        }
    }

    fn add_changes(&mut self, in_use: &Snapshot, waiting: &Snapshot, all: bool) -> Known<()> {
        let right_losses = Sources::pinned().right_losses;
        let compared = compare(in_use, waiting, &Findings::ours()).and_then(|changes| {
            let judged = judge(in_use, waiting, &changes, &right_losses)?;
            Ok((changes, judged))
        });
        let (changes, judged) = compared.map_err(|err| {
            // By itself `err` reads as if the one in use is damaged.
            match update::unusable(&self.place, &Sources::pinned(), waiting) {
                Ok(Some(why)) => cant_compare(Error {
                    why: Some(why),
                    ..Error::new(ErrorKind::Damaged, "")
                }),
                _ => err,
            }
        })?;
        let worse = !judged.reasons().is_empty();
        self.changes_text = changes_text(&changes, &judged, all);
        self.in_use = Some(changes.from.clone());
        self.waiting = Some(changes.to.clone());
        self.changes = Some(changes_report(changes, judged, all));
        self.notes.extend(not_accepted(in_use)?);
        let mut what = what_to_do(&self.place, Spare::Waiting, waiting)?;
        if worse && what == WAITS {
            what = WORSE.into();
        }
        self.notes.push(what);
        Ok(())
    }
}

/// The update that waits is damaged.
fn cant_compare(err: Error) -> Error {
    if err.kind != ErrorKind::Damaged {
        return err;
    }
    let why = err.why.unwrap_or(err.message);
    Error::new(
        ErrorKind::Damaged,
        format!(
            "the update that waits can't be compared or used: {why}. `betterstudio knowledge fetch` \
             gets a new one"
        ),
    )
}

fn changes_report(changes: Changes, judged: Judged, all: bool) -> KnowledgeChanges {
    let list = |names: Vec<String>| KnowledgeList {
        count: names.len(),
        all: if all { names } else { Vec::new() },
    };
    KnowledgeChanges {
        names_added: list(changes.names_added),
        names_gone: list(changes.names_gone),
        newly_deprecated: list(changes.newly_deprecated),
        names_changed: list(changes.names_changed.iter().map(changed_name).collect()),
        pages_added: list(changes.pages_added),
        pages_gone: list(changes.pages_gone),
        pages_changed: list(changes.pages_changed),
        pages_cut: list(changes.pages_cut),
        disagreements: changes
            .disagreements
            .into_iter()
            .map(|of| KnowledgeDisagreement {
                about: of.about,
                pages: of.pages,
                in_its_part: of.in_its_part,
                findings: of.findings,
            })
            .collect(),
        engine_data_not_compared: changes.engine_data_differs,
        answers: KnowledgeAnswers {
            worse: !judged.reasons().is_empty(),
            reasons: judged.reasons(),
            right_page: count(judged.right_page),
            right_nothing: count(judged.right_nothing),
            questions_lost: judged.questions_lost,
            findings: count(judged.ours),
            findings_lost: judged.ours_lost,
            names_lost: list(judged.names_lost),
            names: judged.names,
            pages_lost: list(judged.pages_lost),
            pages: judged.pages,
            exact: count(judged.exact),
            exact_lost: list(judged.exact_lost),
        },
    }
}

fn count(of: Count) -> KnowledgeCount {
    KnowledgeCount {
        before: of.before,
        after: of.after,
        of: of.of,
    }
}

fn changed_name(changed: &ChangedName) -> String {
    format!("{} [{}]", changed.name, changed.what.join(", "))
}

/// The counts first. Everything that is other people's text stands behind `|`, as in a search.
fn changes_text(changes: &Changes, judged: &Judged, all: bool) -> Vec<String> {
    let (from, to) = (&changes.from, &changes.to);
    let mut lines = vec!["What the update that waits changes:".to_string()];
    let docs = |of: &Manifest| of.sources.first().map(|docs| docs.commit_date.clone());
    if docs(to) < docs(from) {
        lines.push("  It is OLDER than the copy in use.".into());
    }
    let at = |source: &SnapshotSource| {
        let short: String = source.commit.chars().take(12).collect();
        let day = source.commit_date.split('T').next().unwrap_or_default();
        format!("{short} ({day})")
    };
    let of = |manifest: &Manifest, name: &str| {
        let source = manifest.sources.iter().find(|of| of.repository == name);
        source.map(at)
    };
    let mut names: Vec<&str> = Vec::new();
    for source in from.sources.iter().chain(&to.sources) {
        if !names.contains(&source.repository.as_str()) {
            names.push(&source.repository);
        }
    }
    for name in names {
        lines.push(match (of(from, name), of(to, name)) {
            (Some(old), Some(new)) if old == new => format!("  {name}: the same, {old}"),
            (Some(old), Some(new)) => format!("  {name}: from {old} to {new}"),
            (Some(old), None) => format!("  {name}: gone, was at {old}"),
            (None, new) => format!("  {name}: new, at {}", new.unwrap_or_default()),
        });
    }
    let (old, new) = (&from.studio_build, &to.studio_build);
    lines.push(if old == new {
        format!("  Studio build of the reference: the same, {new}")
    } else {
        format!("  Studio build of the reference: from {old} to {new}")
    });
    lines.push(format!(
        "  Names: {} added, {} gone, {} newly deprecated, {} otherwise changed",
        changes.names_added.len(),
        changes.names_gone.len(),
        changes.newly_deprecated.len(),
        changes.names_changed.len()
    ));
    if changes.engine_data_differs {
        lines.push("  Only one of the two has the engine data, so it wasn't compared.".into());
        lines.push("  A name counts as deprecated only when its text says so.".into());
    }
    lines.push(format!(
        "  Pages: {} added, {} gone, {} changed",
        changes.pages_added.len(),
        changes.pages_gone.len(),
        changes.pages_changed.len()
    ));
    if !changes.pages_cut.is_empty() {
        let cut = changes.pages_cut.len();
        lines.push(format!(
            "  Of those changed, {cut} lost more than half of their text"
        ));
    }
    lines.push(format!(
        "  Listed disagreements that somebody has to read again: {}",
        changes.disagreements.len()
    ));
    let quoted = |text: &str| format!("  | {}", escape_invisible(text));
    for listed in &changes.disagreements {
        let part = if listed.in_its_part {
            ""
        } else {
            " (only the rest of its page changed)"
        };
        lines.push(format!("    {}{part}", listed.about));
        let findings = listed.findings.iter();
        lines.extend(findings.map(|about| format!("      Our finding: {about}")));
        let pages = listed.pages.iter();
        lines.extend(pages.map(|page| format!("      Page: {}", escape_invisible(page))));
    }
    lines.extend(answers_text(judged, changes.engine_data_differs, all));
    if all {
        let changed: Vec<String> = changes.names_changed.iter().map(changed_name).collect();
        for (what, names) in [
            ("Names added", &changes.names_added),
            ("Names gone", &changes.names_gone),
            ("Names newly deprecated", &changes.newly_deprecated),
            ("Names otherwise changed, and in what", &changed),
            ("Pages added", &changes.pages_added),
            ("Pages gone", &changes.pages_gone),
            ("Pages changed", &changes.pages_changed),
            (
                "Pages that lost more than half their text",
                &changes.pages_cut,
            ),
        ] {
            if !names.is_empty() {
                lines.push(format!("{what} ({}):", names.len()));
                lines.extend(names.iter().map(|name| quoted(name)));
            }
        }
    }
    // Each is one line, so what a changed manifest says can't begin another.
    lines.iter().map(|line| escape_invisible(line)).collect()
}

/// How many of the exact names that got worse are shown without `--all`.
const MOST_SHOWN: usize = 10;

/// Whether the update makes answers worse, and all of our own words that it loses. The names and
/// pages are in the lists of what is gone.
fn answers_text(judged: &Judged, engine_data_differs: bool, all: bool) -> Vec<String> {
    let reasons = judged.reasons();
    let mut lines = Vec::new();
    if reasons.is_empty() {
        lines.push(
            "  Not worse by the rule, which can't see everything: look at what changed.".into(),
        );
    } else {
        lines.push("  It makes answers WORSE by the rule, so it can't be used:".into());
        lines.extend(reasons.iter().map(|reason| format!("    - {reason}")));
    }
    let counted = |what: &str, of: Count| {
        format!(
            "    {what}: {} of {}, before {}",
            of.after, of.of, of.before
        )
    };
    lines.push(counted(
        "Practice questions with the right page",
        judged.right_page,
    ));
    lines.push(counted(
        "Those rightly answered with nothing",
        judged.right_nothing,
    ));
    let lost = |of: &String| format!("      Lost: {of}");
    lines.extend(judged.questions_lost.iter().map(lost));
    lines.push(counted(
        "Our findings and disagreements that come up",
        judged.ours,
    ));
    lines.extend(judged.ours_lost.iter().map(lost));
    let exact = if engine_data_differs {
        "Exact names found, of those that both can tell about"
    } else {
        "Exact names found, with what was said of them"
    };
    lines.push(counted(exact, judged.exact));
    let shown = if all { usize::MAX } else { MOST_SHOWN };
    lines.extend(judged.exact_lost.iter().take(shown).map(lost));
    if judged.exact_lost.len() > shown {
        let more = judged.exact_lost.len() - shown;
        lines.push(format!("      and {more} more: `--all` has them"));
    }
    lines.push(format!(
        "    Gone or cut, and not allowed by name: {} of {} names, {} of {} pages",
        judged.names_lost.len(),
        judged.names,
        judged.pages_lost.len(),
        judged.pages
    ));
    lines
}

/// Files that BetterStudio doesn't delete, because a person put them beside a snapshot. One can
/// be a copy of it, with the engine data in it.
fn added_by_a_person(place: &Place) -> Known<Option<String>> {
    let files = place.added_by_a_person()?;
    if files.is_empty() {
        return Ok(None);
    }
    let mut lines = vec![
        "BetterStudio didn't make these files, so it left them. If one is a copy of the snapshot, \
         it can still have the engine data in it, so delete it yourself:"
            .to_string(),
    ];
    lines.extend(
        files
            .iter()
            .map(|file| format!("  {}", escape_invisible(&file.display().to_string()))),
    );
    Ok(Some(lines.join("\n")))
}

/// `knowledge fetch`.
pub fn fetch(out: Output, args: &FetchArgs) -> u8 {
    let run = || {
        let place = Place::of_this_user()?;
        if args.with_engine_data {
            fetch::allow_engine_data(&place)?;
        }
        let lost = names_are_lost(&place).or_else(|| damaged_until_now(&place));
        let done = fetch::fetch(&place, &Sources::pinned(), &Curl, &mut |step| {
            out.note(step)
        })?;
        fetched(out, place, done, lost)
    };
    finish(out, run().map_err(|err| front(&err)), |shown| {
        show(out, KnowledgeCommand::Fetch, shown)
    })
}

/// What to say when a command deletes copies that nobody can tell apart.
fn names_are_lost(place: &Place) -> Option<String> {
    let lost = place.check_names().is_err();
    lost.then(|| {
        "The file that says which copy is which was missing or damaged, so every copy without a \
         name was deleted."
            .into()
    })
}

/// What to say when a fetch puts a new copy in place of a damaged one, which it does at once.
fn damaged_until_now(place: &Place) -> Option<String> {
    let err = place.open_checked().err()?;
    let why = (err.kind == ErrorKind::Damaged).then(|| err.why.unwrap_or(err.message))?;
    Some(format!(
        "The copy that was in use until now couldn't be used any more, so the new one replaced it \
         at once: {why}."
    ))
}

fn fetched(out: Output, place: Place, done: Fetched, lost: Option<String>) -> Known<Shown> {
    let mut notes: Vec<String> = lost.into_iter().collect();
    match done.now {
        Now::Same => {
            notes.push("No answer changes: it is from the same commits as the one before.".into())
        }
        Now::OtherEngineData => notes.push(
            "It is from the same commits as the one before, so it is in use already. Only what \
             rests on engine data changes in the answers."
                .into(),
        ),
        Now::InUse | Now::Waits => {}
    }
    if done.waiting_deleted {
        notes.push("The update that waited before was deleted.".into());
    }
    if !done.old_one_deleted {
        notes.push(STILL_OPEN.into());
    }
    if !done.manifest.engine_data {
        notes.push(
            "Engine data was left out, because it was removed on this computer. `betterstudio \
             knowledge fetch --with-engine-data` brings it back."
                .into(),
        );
    }
    let mut shown = Shown::new(place, Some(done.manifest), notes);
    if done.now == Now::Waits {
        shown.compare(&mut || out.note(COMPARING), false)?;
    }
    Ok(shown)
}

/// `knowledge use`.
pub fn use_update(out: Output) -> u8 {
    let run = || {
        let place = Place::of_this_user()?;
        let comparing = &mut || out.note(COMPARING);
        let done = update::use_update(&place, &Sources::pinned(), comparing)?;
        Ok(used(place, done))
    };
    finish(out, run().map_err(|err| front(&err)), |shown| {
        show(out, KnowledgeCommand::Use, shown)
    })
}

fn used(place: Place, done: Switched) -> Shown {
    let mut notes = vec!["The update is in use now.".to_string()];
    notes.push(match (done.left, &done.no_way_back) {
        (Left::WasDamaged, _) => {
            "The copy that was in use until now was damaged, so it was deleted.".into()
        }
        (_, None) => {
            "The copy from before is kept: `betterstudio knowledge back` returns to it.".into()
        }
        (_, Some(why)) => format!("Nobody can go back to the copy from before: {why}."),
    });
    if !done.compared {
        notes.push("Nothing was compared, because no copy on this computer could answer.".into());
    }
    if done.engine_data_not_compared {
        notes.push(
            "Its engine data was compared with nothing, because the copy from before has none. \
             So this comparison doesn't make it count as checked."
                .into(),
        );
    }
    if !done.old_one_deleted {
        notes.push(STILL_OPEN.into());
    }
    Shown::new(place, Some(done.now), notes)
}

/// `knowledge back`.
pub fn back(out: Output) -> u8 {
    let run = || {
        let place = Place::of_this_user()?;
        let comparing = &mut || out.note(COMPARING_NEWER);
        let done = update::go_back(&place, &Sources::pinned(), comparing)?;
        let mut notes = vec!["The copy from before the last update is in use again.".to_string()];
        notes.push(
            match done.left {
                Left::Waits | Left::IsBefore => {
                    "The one you went back from waits: `betterstudio knowledge use` returns to it, \
                     unless it is worse by the rule, and `betterstudio knowledge discard` deletes it."
                }
                Left::WaitsInstead => {
                    "The one you went back from waits: `betterstudio knowledge use` returns to it, \
                     unless it is worse by the rule. An update that waited before couldn't be used, \
                     so it was deleted."
                }
                Left::Deleted => {
                    "The one you went back from was deleted, because a newer update waits."
                }
                Left::WasDamaged => "The one you went back from was damaged, so it was deleted.",
            }
            .into(),
        );
        if !done.old_one_deleted {
            notes.push(STILL_OPEN.into());
        }
        Ok(Shown::new(place, Some(done.now), notes))
    };
    finish(out, run().map_err(|err| front(&err)), |shown| {
        show(out, KnowledgeCommand::Back, shown)
    })
}

/// `knowledge discard`.
pub fn discard(out: Output) -> u8 {
    let run = || {
        let place = Place::of_this_user()?;
        let gone = update::throw_away(&place)?;
        let mut notes = vec!["The update that waited is deleted. The copy in use stays.".into()];
        if !gone {
            notes.push(STILL_OPEN.to_string());
        }
        // Throwing one away works beside a damaged copy too.
        let in_use = place
            .open()
            .ok()
            .map(|snapshot| snapshot.manifest().clone());
        Ok(Shown::new(place, in_use, notes))
    };
    finish(out, run().map_err(|err| front(&err)), |shown| {
        show(out, KnowledgeCommand::Discard, shown)
    })
}

/// `knowledge remove-engine-data`.
pub fn remove_engine_data(out: Output) -> u8 {
    let run = || {
        let place = Place::of_this_user()?;
        let lost = names_are_lost(&place);
        let removed = fetch::remove_engine_data(&place)?;
        let (manifest, note) = match removed {
            Removed::NoSnapshot => (
                None,
                "There was no snapshot, so there was nothing to remove.",
            ),
            Removed::DamagedDeleted if lost.is_some() => (
                None,
                "The file that says which copy is which was missing or damaged, and each copy \
                 could still have engine data, so every copy was deleted. Run `betterstudio \
                 knowledge fetch` in a terminal for a new one.",
            ),
            Removed::DamagedDeleted => (
                None,
                "The snapshot was damaged, so every copy was deleted. Run `betterstudio knowledge \
                 fetch` in a terminal for a new one.",
            ),
            Removed::AlreadyGone(manifest) => (Some(manifest), "It had already been removed."),
            Removed::Done(manifest) => (
                Some(manifest),
                "Removed all engine data, also from the copy from before the last update if there \
                 is one. An update that waited was deleted.",
            ),
        };
        let mut notes = vec![note.to_string(), "Later fetches leave it out too.".into()];
        if manifest.is_some() {
            notes.extend(lost);
        }
        notes.extend(added_by_a_person(&place)?);
        Ok(Shown::new(place, manifest, notes))
    };
    finish(out, run().map_err(|err| front(&err)), |shown| {
        show(out, KnowledgeCommand::RemoveEngineData, shown)
    })
}

fn show(out: Output, command: KnowledgeCommand, shown: Shown) -> u8 {
    let report = KnowledgeReport {
        command,
        folder: shown.place.root().display().to_string(),
        snapshot: shown.in_use.map(snapshot_report),
        waiting: shown.waiting.map(snapshot_report),
        before: shown.before.map(snapshot_report),
        changes: shown.changes,
        notes: shown.notes,
    };
    if out.json {
        out.json(&report);
    } else {
        out.human(&text(&report, &shown.changes_text));
    }
    exit::SUCCESS
}

fn snapshot_report(manifest: Manifest) -> KnowledgeSnapshot {
    let missing = if manifest.engine_data {
        Vec::new()
    } else {
        MISSING_WITHOUT_ENGINE_DATA.map(String::from).to_vec()
    };
    KnowledgeSnapshot {
        content_id: manifest.content_id,
        studio_build: manifest.studio_build,
        sources: manifest
            .sources
            .into_iter()
            .map(|source| KnowledgeSource {
                repository: source.repository,
                commit: source.commit,
                commit_date: source.commit_date,
                fetched_at: source.fetched_at,
                records: source.records,
            })
            .collect(),
        symbols: manifest.symbols,
        engine_data: manifest.engine_data,
        missing,
    }
}

fn text(report: &KnowledgeReport, changes: &[String]) -> String {
    // The names and paths in it are other people's.
    if !changes.is_empty() {
        let changes = changes.join("\n") + "\n";
        return wrapped(&changes) + &report.notes.join("\n");
    }
    let mut lines = Vec::new();
    let did_something = matches!(
        report.command,
        KnowledgeCommand::Use | KnowledgeCommand::Back | KnowledgeCommand::Discard
    );
    if did_something {
        lines.extend(report.notes.iter().cloned());
    }
    match &report.snapshot {
        None => lines.push(format!(
            "No knowledge snapshot in {}",
            escape_invisible(&report.folder)
        )),
        Some(snapshot) => {
            let id = escape_invisible(&snapshot.content_id);
            lines.push(format!("Knowledge snapshot {id}"));
            lines.push(format!("  In {}", escape_invisible(&report.folder)));
            describe(&mut lines, snapshot);
        }
    }
    for (what, copy) in [
        ("The update that waits", &report.waiting),
        ("The copy from before the last update", &report.before),
    ] {
        if let Some(copy) = copy {
            lines.push(format!("{what}: {}", escape_invisible(&copy.content_id)));
            describe(&mut lines, copy);
        }
    }
    if !did_something {
        lines.extend(report.notes.iter().cloned());
    }
    lines.join("\n")
}

/// Another program can have changed the manifest that this is from.
fn describe(lines: &mut Vec<String>, snapshot: &KnowledgeSnapshot) {
    lines.push(escape_invisible(&format!(
        "  Engine reference for Studio {}: {} names",
        snapshot.studio_build, snapshot.symbols
    )));
    for source in &snapshot.sources {
        lines.push(escape_invisible(&format!(
            "  {} at {} ({}), {} files, fetched {}",
            source.repository, source.commit, source.commit_date, source.records, source.fetched_at
        )));
    }
    if !snapshot.engine_data {
        lines.push("  Engine data was removed. Missing:".into());
        lines.extend(snapshot.missing.iter().map(|what| format!("    - {what}")));
    }
}

/// `knowledge leaks`.
pub fn leaks(out: Output, args: &LeaksArgs) -> u8 {
    finish(out, look_for_leaks(args), |report| {
        if out.json {
            out.json(&report);
        } else {
            out.human(&leaks_text(&report));
        }
        if report.clean {
            exit::SUCCESS
        } else {
            exit::FAILED
        }
    })
}

fn look_for_leaks(args: &LeaksArgs) -> Result<KnowledgeLeaksReport, FrontDoorError> {
    let snapshot = Place::of_this_user()
        .and_then(|place| place.open_checked())
        .map_err(|err| front(&err))?;
    let index = Index::new(&snapshot).map_err(|err| front(&err))?;
    let mut search = Search {
        report: KnowledgeLeaksReport {
            clean: false,
            leaks: Vec::new(),
            looked_through: 0,
            not_looked_inside: Vec::new(),
            engine_data_compared: index.knows_engine_data(),
            up_to_date: snapshot.manifest().is_up_to_date(),
        },
        index,
    };
    if let Some(since) = &args.since {
        // Git reads an empty name as "nothing", so no commit would be looked at.
        if since.trim().is_empty() {
            return Err(FrontDoorError::invalid(
                "--since needs a commit, such as origin/main, and got an empty one",
            ));
        }
        search.since(&Repository::here()?, since)?;
    } else if args.paths.is_empty() {
        search.repository(&Repository::here()?)?;
    }
    for path in &args.paths {
        if path.as_os_str() == "-" {
            let mut bytes = Vec::new();
            std::io::stdin()
                .read_to_end(&mut bytes)
                .map_err(|err| FrontDoorError::local(format!("couldn't read the input: {err}")))?;
            if bytes.trim_ascii().is_empty() {
                return Err(FrontDoorError::invalid(
                    "nothing came in on standard input. Did the command before this one fail?",
                ));
            }
            search.look("standard input", Some(&bytes), None);
        } else {
            search.path(path)?;
        }
    }
    let mut report = search.report;
    // Nothing to look at isn't a clean answer: whatever should have been here is missing.
    report.clean = report.looked_through > 0
        && report.leaks.is_empty()
        && report.not_looked_inside.is_empty()
        && report.engine_data_compared
        && report.up_to_date;
    Ok(report)
}

/// What a change adds to a file.
#[derive(Default)]
struct Added {
    /// The new or changed lines, from 1.
    lines: HashSet<usize>,
    /// Lines that now follow each other because what stood between them is gone: the first of
    /// each two.
    joined: HashSet<usize>,
}

impl Added {
    /// Whether the change has a part in something on these lines.
    fn touches(&self, first: usize, last: usize) -> bool {
        (first..=last).any(|line| self.lines.contains(&line))
            || (first..last).any(|line| self.joined.contains(&line))
    }
}

/// A search for copies. Whatever it can't read goes into the report, never past it.
struct Search {
    index: Index,
    report: KnowledgeLeaksReport,
}

impl Search {
    /// Looks through one file or message. No `bytes` means it couldn't be read as a file, such as
    /// a submodule. With `added`, only copies that at least one of those lines is part of count:
    /// the rest was there before.
    fn look(&mut self, place: &str, bytes: Option<&[u8]>, added: Option<&Added>) {
        let Some(bytes) = bytes else {
            self.report.not_looked_inside.push(place.into());
            return;
        };
        let contents = Contents::of(bytes);
        if !contents.understood {
            self.report.not_looked_inside.push(place.into());
        } else if contents
            .readings
            .iter()
            .any(|text| text.contains(char::is_alphanumeric))
        {
            self.report.looked_through += 1;
        }
        // Where Git counts lines another way, all of the file counts as added.
        let added = added.filter(|_| contents.lines_as_in_git);
        for text in &contents.readings {
            for finding in self.index.scan(text) {
                if added.is_none_or(|added| added.touches(finding.line, finding.last_line)) {
                    self.report.leaks.push(KnowledgeLeak {
                        place: place.into(),
                        line: finding.line,
                        last_line: finding.last_line,
                        matches: finding.matches,
                        engine_data: finding.engine_data,
                    });
                }
            }
        }
    }

    /// Everything that is in the repository now or would be with the next commit: each file as
    /// Git has it staged, the ones that differ on disk, and the ones Git doesn't track yet.
    fn repository(&mut self, repo: &Repository) -> Result<(), FrontDoorError> {
        for (name, bytes) in repo.staged_files()? {
            self.look(&name, bytes.as_deref(), None);
        }
        for name in repo.names(&["diff"], &["--diff-filter=d"])? {
            let bytes = repo.on_disk(&name)?;
            self.look(&format!("not staged, {name}"), bytes.as_deref(), None);
        }
        self.untracked(repo)
    }

    /// Only what was added since a commit: by each commit after it, whether a later one took it
    /// back or not, by what is staged, and by what isn't yet.
    fn since(&mut self, repo: &Repository, since: &str) -> Result<(), FrontDoorError> {
        let commits = repo.text(&["rev-list", "--end-of-options", &format!("{since}..HEAD")])?;
        for commit in commits.lines() {
            let short = &commit[..commit.len().min(12)];
            let message = repo.git(&[
                "show",
                "--no-patch",
                "--encoding=UTF-8",
                "--format=%B",
                commit,
            ])?;
            self.look(&format!("commit {short}'s message"), Some(&message), None);
            // For a merge, only what the merge itself changed.
            let show = ["show", "--format=", "--remerge-diff", commit];
            for name in repo.names(&show, &["--diff-filter=d"])? {
                let bytes = repo.blob(&format!("{commit}:{name}"));
                let added = repo.added(&show, &name)?;
                let place = format!("commit {short}, {name}");
                self.look(&place, bytes.as_deref(), Some(&added));
            }
        }
        let staged = ["diff", "--cached", "HEAD"];
        for name in repo.names(&staged, &["--diff-filter=d"])? {
            let bytes = repo.blob(&format!(":{name}"));
            let added = repo.added(&staged, &name)?;
            self.look(&format!("staged, {name}"), bytes.as_deref(), Some(&added));
        }
        for name in repo.names(&["diff"], &["--diff-filter=d"])? {
            let bytes = repo.on_disk(&name)?;
            let added = repo.added(&["diff", "HEAD"], &name)?;
            let place = format!("not staged, {name}");
            self.look(&place, bytes.as_deref(), Some(&added));
        }
        self.untracked(repo)
    }

    fn untracked(&mut self, repo: &Repository) -> Result<(), FrontDoorError> {
        for name in repo.names(&["ls-files", "--others", "--exclude-standard"], &[])? {
            let bytes = repo.on_disk(&name)?;
            self.look(&name, bytes.as_deref(), None);
        }
        Ok(())
    }

    /// A file, or every file under a folder. Links inside a folder aren't followed.
    fn path(&mut self, path: &Path) -> Result<(), FrontDoorError> {
        let failed = |err: std::io::Error| {
            FrontDoorError::invalid(format!("couldn't look in {}: {err}", path.display()))
        };
        if !std::fs::metadata(path).map_err(failed)?.is_dir() {
            let bytes = read(path)?;
            self.look(&path.display().to_string(), Some(&bytes), None);
            return Ok(());
        }
        let mut found = Vec::new();
        let mut folders = vec![path.to_path_buf()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).map_err(failed)? {
                let entry = entry.map_err(failed)?;
                let kind = entry.file_type().map_err(failed)?;
                if kind.is_dir() {
                    folders.push(entry.path());
                } else {
                    found.push((entry.path(), kind.is_file()));
                }
            }
        }
        found.sort();
        for (path, is_file) in found {
            let bytes = if is_file { Some(read(&path)?) } else { None };
            self.look(&path.display().to_string(), bytes.as_deref(), None);
        }
        Ok(())
    }
}

/// A file's name and what Git holds for it, if it is a file.
type Named = (String, Option<Vec<u8>>);

/// Names a submodule whatever the settings say, as Git does without any.
const SUBMODULES: &str = "--ignore-submodules=untracked";

/// The Git repository this runs in. A person's own Git settings must not change what is found.
struct Repository {
    top: PathBuf,
}

impl Repository {
    fn here() -> Result<Self, FrontDoorError> {
        let here = Self { top: ".".into() };
        let top = here.text(&["rev-parse", "--show-toplevel"])?;
        Ok(Self {
            top: top.trim_end_matches(['\n', '\r']).into(),
        })
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new("git");
        command.arg("-C").arg(&self.top).arg("--literal-pathspecs");
        for setting in [
            "diff.relative=false",
            "diff.interHunkContext=0",
            "log.showSignature=false",
            "log.showRoot=true",
        ] {
            command.args(["-c", setting]);
        }
        command.args(args);
        command
    }

    fn git(&self, args: &[&str]) -> Result<Vec<u8>, FrontDoorError> {
        let output = self
            .command(args)
            .output()
            .map_err(|err| FrontDoorError::local(format!("couldn't run git: {err}")))?;
        if output.status.success() {
            return Ok(output.stdout);
        }
        let said = String::from_utf8_lossy(&output.stderr);
        Err(FrontDoorError::invalid(format!(
            "git couldn't answer: {}",
            said.trim().lines().next().unwrap_or("no reason given")
        )))
    }

    fn text(&self, args: &[&str]) -> Result<String, FrontDoorError> {
        Ok(String::from_utf8_lossy(&self.git(args)?).into_owned())
    }

    /// The files a command lists, each once.
    fn names(&self, command: &[&str], more: &[&str]) -> Result<Vec<String>, FrontDoorError> {
        let how: &[&str] = if command[0] == "ls-files" {
            &["-z"]
        } else {
            &["-z", "--name-only", "--no-renames", SUBMODULES]
        };
        let list = self.text(&[command, how, more].concat())?;
        let mut seen = HashSet::new();
        Ok(list
            .split('\0')
            .map(|name| name.trim_start_matches('\n'))
            .filter(|name| !name.is_empty() && seen.insert(name.to_string()))
            .map(String::from)
            .collect())
    }

    /// The lines a change adds to one file.
    fn added(&self, change: &[&str], name: &str) -> Result<Added, FrontDoorError> {
        let how = [
            "--unified=0",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            SUBMODULES,
            "--text",
            "--",
            name,
        ];
        let patch = self.text(&[change, &how].concat())?;
        // A line of the file itself starts with a plus or a minus sign.
        let mut added = Added::default();
        for (start, count) in patch.split('\n').filter_map(hunk) {
            if count == 0 {
                added.joined.insert(start);
            } else {
                added.lines.extend(start..start + count);
            }
        }
        Ok(added)
    }

    /// A file as Git holds it, or nothing for what isn't a file, such as a submodule.
    fn blob(&self, name: &str) -> Option<Vec<u8>> {
        self.git(&["cat-file", "blob", name]).ok()
    }

    /// Every file as it is staged, which without changes is as it was last committed.
    fn staged_files(&self) -> Result<Vec<Named>, FrontDoorError> {
        let list = self.text(&["ls-files", "--stage", "-z"])?;
        let entries: Vec<(&str, &str)> = list
            .split('\0')
            .filter_map(|entry| {
                let (about, name) = entry.split_once('\t')?;
                Some((about.split(' ').nth(1)?, name))
            })
            .collect();
        let failed =
            |err: std::io::Error| FrontDoorError::local(format!("couldn't run git: {err}"));
        // One program for all of them: starting one for each takes minutes on Windows.
        let mut child = self
            .command(&["cat-file", "--batch"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(failed)?;
        let mut ask = child.stdin.take().expect("stdin is piped");
        let ids: String = entries.iter().map(|(id, _)| format!("{id}\n")).collect();
        let asking = std::thread::spawn(move || ask.write_all(ids.as_bytes()));
        let mut answers = BufReader::new(child.stdout.take().expect("stdout is piped"));
        let mut files = Vec::new();
        for (_, name) in entries {
            // `<id> blob <size>`, the file and a line break; or `<id> missing`, as for a submodule.
            let mut about = String::new();
            answers.read_line(&mut about).map_err(failed)?;
            let size = match about.split_whitespace().collect::<Vec<_>>()[..] {
                [_, _, size] => size.parse::<usize>().ok(),
                [_, "missing"] => None,
                _ => return Err(FrontDoorError::local("git's answer can't be read")),
            };
            let bytes = match size {
                Some(size) => {
                    let mut bytes = vec![0; size + 1];
                    answers.read_exact(&mut bytes).map_err(failed)?;
                    bytes.pop();
                    Some(bytes)
                }
                None => None,
            };
            // A submodule's commit can be in this repository too.
            files.push((name.to_string(), bytes.filter(|_| about.contains(" blob "))));
        }
        asking
            .join()
            .expect("writing doesn't panic")
            .map_err(failed)?;
        child.wait().map_err(failed)?;
        Ok(files)
    }

    /// What Git would take from the disk: a file's bytes, or where a link points. Nothing for
    /// what isn't either, such as another repository's folder.
    fn on_disk(&self, name: &str) -> Result<Option<Vec<u8>>, FrontDoorError> {
        let path = self.top.join(name);
        let Ok(about) = path.symlink_metadata() else {
            return Ok(None);
        };
        if about.is_symlink() {
            let to = std::fs::read_link(&path).ok();
            return Ok(to.map(|to| to.to_string_lossy().into_owned().into_bytes()));
        }
        if about.is_file() {
            read(&path).map(Some)
        } else {
            Ok(None)
        }
    }
}

/// The first added line's number and how many there are, from `@@ -1,2 +3,4 @@`.
fn hunk(line: &str) -> Option<(usize, usize)> {
    let added = line.strip_prefix("@@ -")?.split(' ').nth(1)?;
    let (start, count) = added
        .strip_prefix('+')?
        .split_once(',')
        .unwrap_or((&added[1..], "1"));
    Some((start.parse().ok()?, count.parse().ok()?))
}

fn read(path: &Path) -> Result<Vec<u8>, FrontDoorError> {
    std::fs::read(path)
        .map_err(|err| FrontDoorError::local(format!("couldn't read {}: {err}", path.display())))
}

fn leaks_text(report: &KnowledgeLeaksReport) -> String {
    let mut lines: Vec<String> = report
        .leaks
        .iter()
        .map(|leak| {
            let what = if leak.engine_data {
                "looks like engine data"
            } else {
                "copied text"
            };
            let to = if leak.last_line > leak.line {
                format!("-{}", leak.last_line)
            } else {
                String::new()
            };
            format!(
                "{}:{}{to}: {what}, from {}",
                escape_invisible(&leak.place),
                leak.line,
                escape_invisible(&leak.matches)
            )
        })
        .collect();
    let looked = format!("{} files and messages", report.looked_through);
    lines.push(if !report.leaks.is_empty() {
        format!(
            "{} possible copies in {looked}. Take out what is copied, or say it in your own words, \
             before you commit or publish.",
            report.leaks.len()
        )
    } else if report.looked_through > 0 && !report.clean {
        format!("Found nothing in {looked}, but that isn't everything:")
    } else if !report.not_looked_inside.is_empty() {
        "Nothing here could be read in full, so this says nothing.".into()
    } else if report.looked_through == 0 {
        "There was nothing to look through, so this says nothing.".into()
    } else {
        format!("Nothing copied. Looked through {looked}.")
    });
    if report.leaks.iter().any(|leak| leak.engine_data) {
        lines.push(
            "Engine data may never be public, and ordinary code can look like it. Somebody must \
             look at each of those lines: take it out if it states a type, a signature or the \
             like, and otherwise name the line in the pull request as ordinary code."
                .into(),
        );
    }
    if !report.not_looked_inside.is_empty() {
        lines.push(format!(
            "{} can't be read by this check, such as pictures and archives. Look at them yourself:",
            report.not_looked_inside.len()
        ));
        let names = report.not_looked_inside.iter();
        lines.extend(names.map(|name| format!("  {}", escape_invisible(name))));
    }
    if !report.engine_data_compared {
        lines.push(
            "This snapshot has no engine data, so none could be recognised. `betterstudio \
             knowledge fetch --with-engine-data` brings it back."
                .into(),
        );
    }
    if !report.up_to_date {
        lines.push(
            "The snapshot is out of date: this BetterStudio pins other commits or reads them in \
             another way. Run `betterstudio knowledge fetch` in a terminal and check again."
                .into(),
        );
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use betterstudio_knowledge::testing::World;

    /// A copy in use and an update that waits.
    fn waits() -> (tempfile::TempDir, World, Shown) {
        let dir = tempfile::tempdir().unwrap();
        let place = Place::at(dir.path().join("knowledge")).unwrap();
        let mut world = World::new();
        world.fetch(&place).unwrap();
        world.move_to('3', "2026-02-03T00:00:00Z");
        world.only_fetch(&place).unwrap();
        (dir, world, Shown::new(place, None, Vec::new()))
    }

    /// The engine data a person takes back is no update, but answers change. An update that has it
    /// while the copy in use doesn't was compared without it.
    #[test]
    fn engine_data_that_only_the_new_copy_has_is_named() {
        let dir = tempfile::tempdir().unwrap();
        let place = Place::at(dir.path().join("knowledge")).unwrap();
        let mut world = World::new();
        let compared_with_nothing = |world: &World| {
            let done = update::use_update(&place, &world.sources, &mut || {}).unwrap();
            let notes = used(place.clone(), done).notes.join("\n");
            notes.contains("Its engine data was compared with nothing")
        };
        world.fetch(&place).unwrap();
        world.move_to('3', "2026-02-03T00:00:00Z");
        world.only_fetch(&place).unwrap();
        assert!(!compared_with_nothing(&world));

        fetch::remove_engine_data(&place).unwrap();
        fetch::allow_engine_data(&place).unwrap();
        world.move_to('4', "2026-02-04T00:00:00Z");
        world.only_fetch(&place).unwrap();
        assert!(compared_with_nothing(&world));

        fetch::remove_engine_data(&place).unwrap();
        fetch::allow_engine_data(&place).unwrap();
        for says in [
            "Only what rests on engine data changes",
            "No answer changes",
        ] {
            let done = world.only_fetch(&place).unwrap();
            let shown = fetched(Output { json: true }, place.clone(), done, None).unwrap();
            assert!(shown.notes.join("\n").contains(says), "{:?}", shown.notes);
        }
    }

    /// Another command takes the update away while `changes` compares it. The copy in use is fine.
    #[test]
    fn an_update_that_is_gone_meanwhile_is_never_shown_as_waiting() {
        type Take = fn(&Place, &mut World);
        let cases: [(&str, Take); 3] = [
            ("deleted", |place, _| {
                update::throw_away(place).unwrap();
            }),
            // Its folder stays, so the comparison itself succeeds.
            ("used", |place, world| {
                update::use_update(place, &world.sources, &mut || {}).unwrap();
            }),
            ("replaced", |place, world| {
                world.move_to('4', "2026-02-04T00:00:00Z");
                world.only_fetch(place).unwrap();
            }),
        ];
        for (what, take) in cases {
            let (_dir, mut world, mut shown) = waits();
            let place = shown.place.clone();
            let err = shown
                .compare(&mut || take(&place, &mut world), false)
                .unwrap_err();
            assert_eq!(err.kind, ErrorKind::NoOther, "{what}: {err}");
            assert!(
                err.message.contains("isn't there any more"),
                "{what}: {err}"
            );
        }
        // At other moments of the comparison. It may also end before that.
        for wait in [50, 150, 300, 500] {
            let (_dir, _world, mut shown) = waits();
            let place = shown.place.clone();
            let done = std::thread::scope(|scope| {
                let mut take = || {
                    let place = &place;
                    scope.spawn(move || {
                        std::thread::sleep(Duration::from_millis(wait));
                        update::throw_away(place).unwrap();
                    });
                };
                shown.compare(&mut take, false)
            });
            if let Err(err) = done {
                assert!(
                    err.message.contains("isn't there any more"),
                    "{wait}: {err}"
                );
            }
        }
    }

    /// `back` leaves a good update waiting, and the copy it was compared with isn't in use any more.
    #[test]
    fn a_copy_that_is_not_in_use_any_more_is_never_shown_as_compared() {
        let (_dir, mut world, mut shown) = waits();
        let place = shown.place.clone();
        update::use_update(&place, &world.sources, &mut || {}).unwrap();
        world.move_to('4', "2026-02-04T00:00:00Z");
        world.only_fetch(&place).unwrap();
        let mut back = || {
            update::go_back(&place, &world.sources, &mut || {}).unwrap();
        };
        let err = shown.compare(&mut back, false).unwrap_err();
        assert_eq!(err.kind, ErrorKind::NoOther, "{err}");
        assert!(err.message.contains("put another copy in use"), "{err}");
    }

    #[test]
    fn a_fetch_says_that_it_replaced_a_damaged_copy() {
        let (_dir, _world, shown) = waits();
        assert_eq!(damaged_until_now(&shown.place), None);
        for entry in std::fs::read_dir(shown.place.root()).unwrap() {
            let notices = entry.unwrap().path().join("NOTICES.txt");
            if notices.exists() {
                std::fs::write(notices, "").unwrap();
            }
        }
        let said = damaged_until_now(&shown.place).unwrap();
        assert!(said.contains("the new one replaced it at once: "), "{said}");
    }
}
