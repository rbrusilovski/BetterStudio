//! Fetches the pinned sources and builds a snapshot from them. The snapshot in use stays in use
//! until the new one is complete, so a fetch that fails or is cut off changes nothing.

use std::fs::{self, File};
use std::path::Path;
use std::time::SystemTime;

use betterstudio_protocol::time::rfc3339;

use crate::archive::{self, Files};
use crate::download::Download;
use crate::error::{Error, ErrorKind, Result};
use crate::import::{KnownLines, import};
use crate::limits;
use crate::meaning::{Change, Model, NEW, is_whole};
use crate::place::{DOWNLOAD, Place};
use crate::sources::{Repository, SourceKind, Sources, files_digest};
use crate::store::{self, Content, Manifest, REVISION, Snapshot, SnapshotSource};
use crate::terms::{check_notices, check_terms};

/// The first line of `NOTICES.txt`, which also marks a snapshot's files as ones to keep out of Git.
pub const KEEP_OUT: &str = "BetterStudio knowledge snapshot: never commit, publish or share it.";

/// What a fetch made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetched {
    /// The new snapshot.
    pub manifest: Manifest,
    /// Whether the snapshot it replaced is gone from the disk. One still open on Windows is
    /// deleted by the next fetch.
    pub old_one_deleted: bool,
}

/// Fetches `sources` and puts the new snapshot in use. `progress` is told each step.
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
        remove(&archive)?;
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
    progress("building the snapshot");
    let manifest = store::write(
        building.folder(),
        Content {
            studio_build: &studio_build,
            sources: from,
            records: &records,
            notices: &notices,
            engine_data: !place.engine_data_refused(),
        },
    )?;
    limits::check(&Snapshot::open(building.folder())?, sources)?;
    let old_one_deleted = change.put_in_use(building)?;
    Ok(Fetched {
        manifest,
        old_one_deleted,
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
        remove(to)?;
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

fn remove(path: &Path) -> Result<()> {
    fs::remove_file(path).map_err(|err| Error::io("delete a download", &err))
}

/// Credit B: the link, the copyright lines and the full license text.
fn add_notice(notices: &mut String, repo: &Repository, terms: &Files) {
    notices.push_str(&format!(
        "\n{}\nhttps://github.com/{} at {}\n",
        "=".repeat(72),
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
            "\n--- {} ---\n\n{}\n",
            license.path,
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
    /// It had none.
    AlreadyGone(Manifest),
    /// It is gone, and everything else is still there.
    Done(Manifest),
}

/// Removes everything of row 3b from this computer, and keeps it out of later fetches.
pub fn remove_engine_data(place: &Place) -> Result<Removed> {
    let change = place.change()?;
    // First, so that even if the rest is cut off no later fetch brings it back.
    change.refuse_engine_data(true)?;
    let still_there = || {
        Err(Error::new(
            ErrorKind::Busy,
            "the snapshot in use has no engine data now, but an old copy couldn't be deleted, \
             probably because another program has it open. Close it and run this command again",
        ))
    };
    let snapshot = match place.open() {
        Ok(snapshot) => snapshot,
        Err(err) if err.kind == ErrorKind::NoSnapshot => return Ok(Removed::NoSnapshot),
        Err(err) if err.kind == ErrorKind::Damaged => {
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
        return if change.nothing_unused_left() {
            Ok(Removed::AlreadyGone(manifest))
        } else {
            still_there()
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
    if change.put_in_use(building)? {
        Ok(Removed::Done(manifest))
    } else {
        still_there()
    }
}

/// Lets the next fetch bring row 3b back.
pub fn allow_engine_data(place: &Place) -> Result<()> {
    place.change()?.refuse_engine_data(false)
}

/// Downloads the files of `model` that aren't there yet, or are damaged. Each is only kept when its
/// SHA-256 is the expected one. Returns whether anything was downloaded.
///
/// Only a person's command calls this. Nothing an agent can reach through BetterStudio may: the
/// core refuses everything that uses the internet (decision 0006 rule 8).
pub fn fetch_model(
    place: &Place,
    model: &Model,
    download: &dyn Download,
    progress: &mut dyn FnMut(&str),
) -> Result<bool> {
    let change = Change::begin(place)?;
    let mut fetched = false;
    for (name, file) in model.files() {
        if is_whole(&change.folder.join(name), &file.sha256)? {
            continue;
        }
        progress(&format!("fetching the model's {name}"));
        // Left over from one that was cut off.
        change.clean();
        let new = change.folder.join(NEW);
        let done = download.get(&file.url, &new).and_then(|()| {
            if is_whole(&new, &file.sha256)? {
                return change.put(name);
            }
            Err(Error::new(
                ErrorKind::Download,
                format!(
                    "stopped: what {} sent isn't the file that BetterStudio expects, so it wasn't \
                     kept. The search goes by words alone, as before",
                    file.url
                ),
            ))
        });
        if done.is_err() {
            change.clean();
        }
        done?;
        fetched = true;
    }
    Ok(fetched)
}
