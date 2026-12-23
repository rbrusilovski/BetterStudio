//! `betterstudio knowledge` (roadmap 2D): this computer's copy of the sources decision 0016
//! accepts. These run in the CLI itself, not the daemon, so nothing an agent reaches through
//! BetterStudio's operations can start a download.

use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

use betterstudio_knowledge::download::Curl;
use betterstudio_knowledge::error::{Error, ErrorKind};
use betterstudio_knowledge::fetch::{self, Removed};
use betterstudio_knowledge::leaks::Index;
use betterstudio_knowledge::place::Place;
use betterstudio_knowledge::sources::Sources;
use betterstudio_knowledge::store::{MISSING_WITHOUT_ENGINE_DATA, Manifest};
use betterstudio_protocol::ErrorCode;
use betterstudio_sdk::frontdoor::reports::{
    KnowledgeCommand, KnowledgeLeak, KnowledgeLeaksReport, KnowledgeReport, KnowledgeSnapshot,
    KnowledgeSource,
};
use betterstudio_sdk::frontdoor::{FrontDoorError, exit};

use crate::args::{FetchArgs, LeaksArgs};
use crate::output::Output;

/// A knowledge problem as this CLI reports it.
fn front(err: &Error) -> FrontDoorError {
    let message = err.message.clone();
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
        | ErrorKind::Busy
        | ErrorKind::Download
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

/// `knowledge status`.
pub fn status(out: Output) -> u8 {
    let look = || {
        let place = Place::of_this_user()?;
        let snapshot = place.open()?;
        snapshot.verify()?;
        let mut notes = vec!["Checked: nothing in it is damaged.".to_string()];
        let manifest = snapshot.manifest().clone();
        if !same_commits(&manifest) {
            notes.push(
                "This BetterStudio pins other commits. Run `betterstudio knowledge fetch` in a \
                 terminal to get them."
                    .into(),
            );
        }
        Ok((place, Some(manifest), notes))
    };
    finish(out, look().map_err(|err| front(&err)), |found| {
        show(out, KnowledgeCommand::Status, found)
    })
}

/// Whether a snapshot is from the commits this build pins.
fn same_commits(manifest: &Manifest) -> bool {
    let pinned = Sources::pinned().repositories;
    pinned.len() == manifest.sources.len()
        && pinned
            .iter()
            .zip(&manifest.sources)
            .all(|(pin, source)| pin.name == source.repository && pin.commit == source.commit)
}

/// `knowledge fetch`.
pub fn fetch(out: Output, args: &FetchArgs) -> u8 {
    let run = || {
        let place = Place::of_this_user()?;
        if args.with_engine_data {
            fetch::allow_engine_data(&place)?;
        }
        let done = fetch::fetch(&place, &Sources::pinned(), &Curl, &mut |step| {
            out.note(step)
        })?;
        let mut notes = Vec::new();
        if !done.old_one_deleted {
            notes.push(
                "The snapshot this one replaced is still open in another program. The next fetch \
                 deletes it."
                    .to_string(),
            );
        }
        if !done.manifest.engine_data {
            notes.push(
                "Engine data was left out, because it was removed on this computer. \
                 `betterstudio knowledge fetch --with-engine-data` brings it back."
                    .into(),
            );
        }
        Ok((place, Some(done.manifest), notes))
    };
    finish(out, run().map_err(|err| front(&err)), |found| {
        show(out, KnowledgeCommand::Fetch, found)
    })
}

/// `knowledge remove-engine-data`.
pub fn remove_engine_data(out: Output) -> u8 {
    let run = || {
        let place = Place::of_this_user()?;
        let (manifest, note) = match fetch::remove_engine_data(&place)? {
            Removed::NoSnapshot => (
                None,
                "There was no snapshot, so there was nothing to remove.",
            ),
            Removed::DamagedDeleted => (
                None,
                "The snapshot was damaged, so all of it was deleted. Run `betterstudio knowledge \
                 fetch` in a terminal for a new one.",
            ),
            Removed::AlreadyGone(manifest) => (Some(manifest), "It had already been removed."),
            Removed::Done(manifest) => (Some(manifest), "Removed all engine data."),
        };
        let notes = vec![note.to_string(), "Later fetches leave it out too.".into()];
        Ok((place, manifest, notes))
    };
    finish(out, run().map_err(|err| front(&err)), |found| {
        show(out, KnowledgeCommand::RemoveEngineData, found)
    })
}

fn show(
    out: Output,
    command: KnowledgeCommand,
    (place, manifest, notes): (Place, Option<Manifest>, Vec<String>),
) -> u8 {
    let report = KnowledgeReport {
        command,
        folder: place.root().display().to_string(),
        snapshot: manifest.map(snapshot_report),
        notes,
    };
    if out.json {
        out.json(&report);
    } else {
        out.human(&text(&report));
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

fn text(report: &KnowledgeReport) -> String {
    let mut lines = Vec::new();
    match &report.snapshot {
        None => lines.push(format!("No knowledge snapshot in {}", report.folder)),
        Some(snapshot) => {
            lines.push(format!("Knowledge snapshot {}", snapshot.content_id));
            lines.push(format!("  In {}", report.folder));
            lines.push(format!(
                "  Engine reference for Studio {}: {} names",
                snapshot.studio_build, snapshot.symbols
            ));
            for source in &snapshot.sources {
                lines.push(format!(
                    "  {} at {} ({}), {} files, fetched {}",
                    source.repository,
                    source.commit,
                    source.commit_date,
                    source.records,
                    source.fetched_at
                ));
            }
            if !snapshot.engine_data {
                lines.push("  Engine data was removed. Missing:".into());
                lines.extend(snapshot.missing.iter().map(|what| format!("    - {what}")));
            }
        }
    }
    lines.extend(report.notes.iter().cloned());
    lines.join("\n")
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
        .and_then(|place| place.open())
        .map_err(|err| front(&err))?;
    let index = Index::new(&snapshot).map_err(|err| front(&err))?;
    let mut report = KnowledgeLeaksReport {
        clean: true,
        leaks: Vec::new(),
        looked_through: 0,
        not_looked_inside: Vec::new(),
        engine_data_compared: index.knows_engine_data(),
    };
    let mut look = |text: Text| {
        if is_packed(&text.bytes) {
            report.not_looked_inside.push(text.place);
            return;
        }
        report.looked_through += text.files();
        for finding in index.scan(&String::from_utf8_lossy(&text.bytes)) {
            // In a patch, a line's own file and number are more use than its place in the patch.
            let (place, line) = text.place_of(finding.line);
            let (_, last_line) = text.place_of(finding.last_line);
            report.leaks.push(KnowledgeLeak {
                place,
                line,
                last_line: last_line.max(line),
                matches: finding.matches,
                engine_data: finding.engine_data,
            });
        }
    };
    if let Some(since) = &args.since {
        let commits = git(&["rev-list", "--end-of-options", &format!("{since}..HEAD")])?;
        for commit in commits.lines() {
            let message = git(&["show", "--no-patch", "--format=%B", commit])?;
            let short = &commit[..commit.len().min(12)];
            look(Text::file(
                format!("commit {short}'s message"),
                message.into(),
            ));
            // For a merge, only what the merge itself changed.
            let show = ["show", "--format=", "--remerge-diff"];
            let patch = git(&[&show[..], &PATCH[..], &[commit]].concat())?;
            look(Text::patch(&format!("commit {short}, "), &patch));
        }
        let patch = git(&[&["diff"], &PATCH[..], &["HEAD"]].concat())?;
        look(Text::patch("not committed, ", &patch));
        for (name, path) in repository_files(&["--others"])? {
            look(Text::file(name, read(&path)?));
        }
    } else if args.paths.is_empty() {
        for (name, path) in repository_files(&["--cached", "--others"])? {
            look(Text::file(name, read(&path)?));
        }
    }
    for path in &args.paths {
        if path.as_os_str() == "-" {
            let mut bytes = Vec::new();
            std::io::stdin()
                .read_to_end(&mut bytes)
                .map_err(|err| FrontDoorError::local(format!("couldn't read the input: {err}")))?;
            look(Text::file("standard input".into(), bytes));
            continue;
        }
        for file in files_in(path)? {
            look(Text::file(file.display().to_string(), read(&file)?));
        }
    }
    report.clean = report.leaks.is_empty();
    Ok(report)
}

/// How `git show` and `git diff` are asked for a patch: added lines only, whatever a person's own
/// Git settings say, and text inside files Git takes for binary too.
const PATCH: [&str; 6] = [
    "--unified=0",
    "--no-color",
    "--no-ext-diff",
    "--no-textconv",
    "--no-renames",
    "--text",
];

/// Something to look through, and where each of its lines is from.
struct Text {
    place: String,
    bytes: Vec<u8>,
    /// For a patch: each line's file and number.
    lines: Vec<(String, usize)>,
    is_patch: bool,
}

impl Text {
    fn file(place: String, bytes: Vec<u8>) -> Self {
        Self {
            place,
            bytes,
            lines: Vec::new(),
            is_patch: false,
        }
    }

    /// The lines a patch adds. The ones it takes away were there before.
    fn patch(whose: &str, patch: &str) -> Self {
        let mut text = String::new();
        let mut lines = Vec::new();
        let mut file = String::new();
        let (mut number, mut left) = (0, 0_usize);
        for line in patch.split('\n') {
            if left > 0 && line.starts_with('+') {
                text.push_str(&line[1..]);
                text.push('\n');
                lines.push((format!("{whose}{file}"), number));
                number += 1;
                left -= 1;
            } else if left == 0
                && let Some(name) = line.strip_prefix("+++ ")
            {
                file = name.strip_prefix("b/").unwrap_or(name).to_string();
            } else if let Some((start, count)) = hunk(line) {
                (number, left) = (start, count);
            }
        }
        Self {
            place: format!("{whose}the whole patch"),
            bytes: text.into_bytes(),
            lines,
            is_patch: true,
        }
    }

    /// How many files it holds: a patch can hold any number, or none.
    fn files(&self) -> usize {
        if self.is_patch {
            let files: HashSet<&str> = self.lines.iter().map(|(file, _)| &**file).collect();
            files.len()
        } else {
            1
        }
    }

    fn place_of(&self, line: usize) -> (String, usize) {
        self.lines
            .get(line.saturating_sub(1))
            .cloned()
            .unwrap_or_else(|| (self.place.clone(), line))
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

/// The files of the repository this runs in that `git ls-files` lists with `which`, leaving out
/// ignored ones: each one's name and path.
fn repository_files(which: &[&str]) -> Result<Vec<(String, PathBuf)>, FrontDoorError> {
    let top = git(&["rev-parse", "--show-toplevel"])?;
    let top = top.trim_end_matches(['\n', '\r']);
    let list = git(&[&["-C", top, "ls-files", "-z", "--exclude-standard"], which].concat())?;
    Ok(list
        .split('\0')
        .filter(|name| !name.is_empty())
        .map(|name| (name.to_string(), Path::new(top).join(name)))
        // A tracked file that was deleted, a link or a submodule has no text of its own.
        .filter(|(_, path)| path.symlink_metadata().is_ok_and(|meta| meta.is_file()))
        .collect())
}

/// Whether a file is a picture or packed in a way that hides its words.
fn is_packed(bytes: &[u8]) -> bool {
    const STARTS: [&[u8]; 9] = [
        b"\x1f\x8b",         // gzip
        b"PK\x03\x04",       // zip, docx, xlsx
        b"\x28\xb5\x2f\xfd", // zstd, Blender files
        b"\x89PNG",          // png
        b"\xff\xd8\xff",     // jpeg
        b"RIFF",             // webp, wav
        b"%PDF",             // pdf
        b"<roblox!",         // rbxl and rbxm
        b"BZh",              // bzip2
    ];
    STARTS.iter().any(|start| bytes.starts_with(start))
}

fn git(args: &[&str]) -> Result<String, FrontDoorError> {
    let output = Command::new("git")
        .args(args)
        .output()
        .map_err(|err| FrontDoorError::local(format!("couldn't run git: {err}")))?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    let said = String::from_utf8_lossy(&output.stderr);
    Err(FrontDoorError::invalid(format!(
        "git couldn't answer: {}",
        said.trim().lines().next().unwrap_or("no reason given")
    )))
}

/// A file, or every file under a folder. Links inside a folder aren't followed.
fn files_in(path: &Path) -> Result<Vec<PathBuf>, FrontDoorError> {
    let failed = |err: std::io::Error| {
        FrontDoorError::invalid(format!("couldn't look in {}: {err}", path.display()))
    };
    if !std::fs::metadata(path).map_err(failed)?.is_dir() {
        return Ok(vec![path.into()]);
    }
    let mut files = Vec::new();
    let mut folders = vec![path.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).map_err(failed)? {
            let entry = entry.map_err(failed)?;
            let kind = entry.file_type().map_err(failed)?;
            if kind.is_dir() {
                folders.push(entry.path());
            } else if kind.is_file() {
                files.push(entry.path());
            }
        }
    }
    files.sort();
    Ok(files)
}

fn leaks_text(report: &KnowledgeLeaksReport) -> String {
    let mut lines: Vec<String> = report
        .leaks
        .iter()
        .map(|leak| {
            let what = if leak.engine_data {
                "engine data, which may never be public"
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
                leak.place, leak.line, leak.matches
            )
        })
        .collect();
    lines.push(if report.clean {
        format!(
            "Nothing copied. Looked through {} files and messages.",
            report.looked_through
        )
    } else {
        format!(
            "{} possible copies in {} files and messages. Take them out, or rewrite them in your own words, \
             before you commit or publish.",
            report.leaks.len(),
            report.looked_through
        )
    });
    if !report.not_looked_inside.is_empty() {
        lines.push(format!(
            "{} files are pictures or packed, and weren't looked inside.",
            report.not_looked_inside.len()
        ));
    }
    if !report.engine_data_compared {
        lines.push("Engine data wasn't compared: this snapshot has none.".into());
    }
    lines.join("\n")
}
