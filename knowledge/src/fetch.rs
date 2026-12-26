//! Fetches the pinned sources and builds a snapshot from them. The snapshot in use stays in use, so
//! a fetch that fails or is cut off changes nothing. One that brings something else waits until a
//! person has seen what it changes and uses it ([`crate::update`]).

use std::fs::{self, File};
use std::path::Path;
use std::time::SystemTime;

use betterstudio_protocol::time::rfc3339;

use crate::archive::{self, Files};
use crate::download::Download;
use crate::error::{Error, ErrorKind, Result};
use crate::import::{KnownLines, import};
use crate::limits;
use crate::place::{Change, DOWNLOAD, Place, Spare};
use crate::sources::{Repository, SourceKind, Sources, files_digest};
use crate::store::{self, Content, Manifest, REVISION, Snapshot, SnapshotSource, Standing};
use crate::terms::{above_a_license, above_a_source, check_notices, check_terms};

/// The first line of `NOTICES.txt`, which also marks a snapshot's files as ones to keep out of Git.
pub const KEEP_OUT: &str = "BetterStudio knowledge snapshot: never commit, publish or share it.";

/// What became of a fetched snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Now {
    /// It is in use: there was none, or none that could be read, to compare it with.
    InUse,
    /// It is in use, in place of one with the same content.
    Same,
    /// It is in use, in place of one from the same commits: only one of the two has engine data.
    OtherEngineData,
    /// It waits. Answers still come from the one that was in use.
    Waits,
}

/// What a fetch made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetched {
    /// The new snapshot.
    pub manifest: Manifest,
    /// What became of it.
    pub now: Now,
    /// Whether an update waited before, which is gone.
    pub waiting_deleted: bool,
    /// Whether the snapshot it replaced, if any, is gone from the disk. One still open on Windows
    /// is deleted by the next fetch.
    pub old_one_deleted: bool,
}

/// Fetches `sources`. The new snapshot is put in use at once only when that changes no answer, or
/// when there is none to compare it with. Otherwise it waits, in place of any that waited before.
/// `progress` is told each step.
///
/// Only a person's command calls this. Nothing an agent can reach through BetterStudio may: the
/// core refuses everything that uses the internet (decision 0006 rule 8).
pub fn fetch(
    place: &Place,
    sources: &Sources,
    download: &dyn Download,
    progress: &mut dyn FnMut(&str),
) -> Result<Fetched> {
    let change = place.change()?;
    let names = place.check_names();
    let mut waiting_deleted = false;
    build(
        &change,
        place,
        sources,
        download,
        progress,
        &mut waiting_deleted,
    )
    .map_err(|mut err| {
        if waiting_deleted {
            err.message += ". The update that waited is gone: it was deleted to make room";
        }
        if names.is_err() {
            err.message += ". The file that says which copy is which is still missing or damaged. \
                            No copy was deleted";
        }
        err
    })
}

/// Everything of [`fetch`] that can fail. `waiting_deleted` is set once the update that waited is
/// gone, whatever happens after that.
fn build(
    change: &Change<'_>,
    place: &Place,
    sources: &Sources,
    download: &dyn Download,
    progress: &mut dyn FnMut(&str),
    waiting_deleted: &mut bool,
) -> Result<Fetched> {
    let building = change.build()?;
    let archive = building.folder().join(DOWNLOAD);

    progress("checking that every license is still the one decision 0016 accepted");
    for repo in &sources.repositories {
        check_todays_terms(repo, download, &archive)?;
    }
    let mut records = Vec::new();
    let mut from = Vec::new();
    let mut notices = format!(
        "{KEEP_OUT}\nIt holds full copies of other people's work (decision 0016). Their licenses \
         follow.\n"
    );
    let mut studio_build = None;
    let mut roblox_docs = KnownLines::default();
    for repo in &sources.repositories {
        progress(&format!("fetching {} at {}", repo.name, &repo.commit[..12]));
        download
            .get(&repo.archive_url(), &archive)
            .map_err(|err| match err.kind {
                ErrorKind::Missing => gone(repo, &format!("the pinned commit {}", repo.commit)),
                _ => err,
            })?;
        let fetched_at = rfc3339(SystemTime::now());
        let (terms, files) = read_archive(repo, &archive)?;
        empty(&archive)?;
        check_terms(repo, &terms, "at the pinned commit")?;
        check_notices(repo, &files)?;
        let found = files_digest(files.iter().map(|(path, bytes)| (&**path, &**bytes)));
        if found != repo.files_sha256 {
            return Err(Error::new(
                ErrorKind::Download,
                format!(
                    "stopped: what {} sent for {} isn't what knowledge/sources.json expects \
                     (files_sha256 is {found}). Nothing was changed on this computer",
                    repo.name, repo.commit
                ),
            ));
        }
        if repo.kind == SourceKind::CreatorDocs {
            roblox_docs.add(&files);
        }
        let imported = import(repo, &files, &roblox_docs)?;
        studio_build = studio_build.or(imported.studio_build);
        records.extend(imported.records);
        add_notice(&mut notices, repo, &terms);
        from.push(SnapshotSource {
            id: repo.id.clone(),
            repository: repo.name.clone(),
            commit: repo.commit.clone(),
            commit_date: repo.commit_date.clone(),
            fetched_at,
            records: 0,
        });
    }
    let studio_build = studio_build.ok_or_else(|| {
        Error::new(
            ErrorKind::Unreadable,
            "no source says which Studio build it is for",
        )
    })?;
    if records.iter().all(|record| record.symbols.is_empty()) {
        return Err(Error::new(
            ErrorKind::Unreadable,
            "stopped: no source has a single API name, so nothing could be looked up. Nothing was \
             changed on this computer",
        ));
    }
    let one_waited = change.has(Spare::Waiting).unwrap_or_default();
    // It would be replaced anyway, and with it there would be four copies for a moment. That is
    // better than losing one, so when nobody can tell them apart all stay until the new one is there.
    if place.check_names().is_ok() {
        *waiting_deleted = one_waited;
        change.delete_spare(Spare::Waiting)?;
    }
    progress("building the snapshot");
    let content = Content {
        studio_build: &studio_build,
        sources: from,
        records: &records,
        notices: &notices,
        engine_data: !place.engine_data_refused(),
    };
    let manifest = store::write(building.folder(), content)?;
    limits::check(&Snapshot::open(building.folder())?, sources)?;
    let now = becomes(place, &manifest)?;
    let old_one_deleted = match now {
        Now::InUse | Now::Same | Now::OtherEngineData => change.put_in_use(building)?,
        Now::Waits => change.put_aside(building, Spare::Waiting)?,
    };
    Ok(Fetched {
        manifest,
        now,
        waiting_deleted: one_waited,
        old_one_deleted,
    })
}

/// What becomes of a snapshot that was just fetched.
fn becomes(place: &Place, new: &Manifest) -> Result<Now> {
    let in_use = match place.open_checked() {
        Ok(snapshot) => snapshot.manifest().clone(),
        // Nothing is answered from it, so there are no answers that this one could make worse.
        Err(err) if matches!(err.kind, ErrorKind::NoSnapshot | ErrorKind::Damaged) => {
            return Ok(Now::InUse);
        }
        Err(err) => return Err(err),
    };
    if in_use.standing() == Standing::Wrong {
        return Ok(Now::InUse);
    }
    if new.standing() == Standing::Wrong {
        return Err(Error::new(
            ErrorKind::Unreadable,
            format!(
                "stopped: the pinned commits gave something else than this BetterStudio expects \
                 (content id {}). The snapshot in use wasn't changed. Tell Rik or Tay",
                new.content_id
            ),
        ));
    }
    let commits = |of: &Manifest| -> Vec<(String, String)> {
        let sources = of.sources.iter();
        let commit = |source: &SnapshotSource| (source.repository.clone(), source.commit.clone());
        sources.map(commit).collect()
    };
    let same_files = commits(&in_use) == commits(new) && in_use.revision == new.revision;
    Ok(if in_use.content_id == new.content_id {
        Now::Same
    } else if same_files && in_use.engine_data != new.engine_data {
        // That is what the person just chose, not an update.
        Now::OtherEngineData
    } else {
        Now::Waits
    })
}

/// Checks the license files and sentences as they are on the source's branch right now: a pinned
/// commit can't show that its owner has since changed their mind.
fn check_todays_terms(repo: &Repository, download: &dyn Download, to: &Path) -> Result<()> {
    let mut files = Files::new();
    for path in repo.terms_files() {
        download
            .get(&repo.current_url(path), to)
            .map_err(|err| match err.kind {
                ErrorKind::Missing => gone(repo, &format!("{path} (or the whole repository)")),
                _ => err,
            })?;
        let bytes = fs::read(to).map_err(|err| Error::io("read a license", &err))?;
        empty(to)?;
        files.insert(path.into(), bytes);
    }
    check_terms(repo, &files, "as it is today")
}

/// Something decision 0016 rests on isn't on GitHub any more.
fn gone(repo: &Repository, what: &str) -> Error {
    Error::new(
        ErrorKind::TermsChanged,
        format!(
            "stopped: {what} is gone from {}. Decision 0016 rests on it, so ask Rik or Tay before \
             fetching again. Nothing was changed on this computer",
            repo.name
        ),
    )
}

/// The license files, and the files decision 0016 accepts.
fn read_archive(repo: &Repository, archive: &Path) -> Result<(Files, Files)> {
    let name = repo.name.split('/').next_back().unwrap_or_default();
    let folder = format!("{name}-{}", repo.commit);
    let terms_files = repo.terms_files();
    let file = File::open(archive).map_err(|err| Error::io("read the download", &err))?;
    let mut all = archive::read(std::io::BufReader::new(file), &folder, |path| {
        repo.takes(path) || terms_files.contains(&path)
    })
    .map_err(|err| Error::new(err.kind, format!("{}: {err}", repo.name)))?;
    let terms = all
        .iter()
        .filter(|(path, _)| terms_files.contains(&path.as_str()))
        .map(|(path, bytes)| (path.clone(), bytes.clone()))
        .collect();
    all.retain(|path, _| repo.takes(path));
    Ok((terms, all))
}

/// The file itself stays, as the mark of a folder that isn't finished. Empty, so that a download
/// that brings nothing is never taken for the one before it.
fn empty(path: &Path) -> Result<()> {
    File::create(path)
        .map(drop)
        .map_err(|err| Error::io("delete a download", &err))
}

/// Credit B: the link, the copyright lines and the full license text.
fn add_notice(notices: &mut String, repo: &Repository, terms: &Files) {
    notices.push_str(&format!(
        "\n{}\nhttps://github.com/{} at {}\n",
        above_a_source(),
        repo.name,
        repo.commit
    ));
    for words in &repo.copyright {
        notices.push_str(&format!("Copyright (c) {words}\n"));
    }
    if let Some(more) = &repo.also_credit {
        notices.push_str(&format!("{more}\n"));
    }
    for license in &repo.licenses {
        let text = terms.get(&license.path).map(Vec::as_slice).unwrap_or(b"");
        notices.push_str(&format!(
            "\n{}\n\n{}\n",
            above_a_license(&license.path),
            String::from_utf8_lossy(text).trim_end()
        ));
    }
}

/// What removing the engine data did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Removed {
    /// There was no snapshot. Later ones are built without it.
    NoSnapshot,
    /// The snapshot was damaged, so all of it was deleted.
    DamagedDeleted,
    /// No copy had any.
    AlreadyGone(Manifest),
    /// It is gone, and everything else is still there.
    Done(Manifest),
}

/// Removes everything of row 3b from this computer, and keeps it out of later fetches. The snapshot
/// from before the one in use loses it too. One that waits is deleted: a fetch brings it back.
pub fn remove_engine_data(place: &Place) -> Result<Removed> {
    let change = place.change()?;
    // First, so that even if the rest is cut off no later fetch brings it back.
    change.refuse_engine_data(true)?;
    let still_there = || {
        Err(Error::new(
            ErrorKind::Busy,
            "the snapshot in use has no engine data now, but another copy couldn't be deleted, \
             probably because another program has it open. Close it and run this command again",
        ))
    };
    let any_copy = change.any_copy()?;
    change.delete_spare(Spare::Waiting)?;
    // One without a name could still have it. Deleted first, so that there are never four copies.
    let all_gone = change.nothing_unused_left();
    let snapshot = match place.open() {
        Ok(snapshot) => snapshot,
        Err(err) if err.kind == ErrorKind::NoSnapshot && !any_copy => {
            return if all_gone {
                Ok(Removed::NoSnapshot)
            } else {
                still_there()
            };
        }
        // Without a name, none can be read, and each could still have it.
        Err(err) if matches!(err.kind, ErrorKind::NoSnapshot | ErrorKind::Damaged) => {
            return if change.delete_all()? {
                Ok(Removed::DamagedDeleted)
            } else {
                still_there()
            };
        }
        Err(err) => return Err(err),
    };
    // What an earlier version left of it is removed again.
    if !snapshot.manifest().engine_data && snapshot.manifest().revision == REVISION {
        let manifest = snapshot.manifest().clone();
        drop(snapshot);
        // A removal that was cut off can have left it there.
        let was_before = match place.open_spare(Spare::Before) {
            Ok(before) => before.is_some_and(|before| before.manifest().engine_data),
            Err(_) => true,
        };
        return if !(remove_from_the_one_before(place, &change)? && change.nothing_unused_left()) {
            still_there()
        } else if was_before {
            Ok(Removed::Done(manifest))
        } else {
            Ok(Removed::AlreadyGone(manifest))
        };
    }
    let building = change.build()?;
    let copied = snapshot.copy_without_engine_data(building.folder());
    drop(snapshot);
    let manifest = match copied {
        Ok(manifest) => manifest,
        Err(err) if err.kind == ErrorKind::Damaged => {
            drop(building);
            return if change.delete_all()? {
                Ok(Removed::DamagedDeleted)
            } else {
                still_there()
            };
        }
        Err(err) => return Err(err),
    };
    let old_one_deleted = change.put_in_use(building)?;
    if remove_from_the_one_before(place, &change)? && old_one_deleted {
        Ok(Removed::Done(manifest))
    } else {
        still_there()
    }
}

/// Takes row 3b out of the snapshot from before the one in use, if there is one. A damaged one is
/// deleted. Returns whether nothing of what was replaced is left on disk.
fn remove_from_the_one_before(place: &Place, change: &Change<'_>) -> Result<bool> {
    let before = match place.open_spare(Spare::Before) {
        Ok(None) => return Ok(true),
        Ok(Some(before)) => before,
        Err(err) if err.kind == ErrorKind::Damaged => return change.delete_spare(Spare::Before),
        Err(err) => return Err(err),
    };
    if !before.manifest().engine_data && before.manifest().revision == REVISION {
        return Ok(true);
    }
    let building = change.build()?;
    let copied = before.copy_without_engine_data(building.folder());
    drop(before);
    copied?;
    change.put_aside(building, Spare::Before)
}

/// Lets the next fetch bring row 3b back.
pub fn allow_engine_data(place: &Place) -> Result<()> {
    place.change()?.refuse_engine_data(false)
}
