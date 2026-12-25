//! `betterstudio knowledge` (roadmap 2D): this computer's copy of the sources decision 0016
//! accepts. These run in the CLI itself, not the daemon, so nothing an agent reaches through
//! BetterStudio's operations can start a download.

use std::collections::HashSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use betterstudio_knowledge::download::{Curl, CurlAcrossSites};
use betterstudio_knowledge::error::{Error, ErrorKind};
use betterstudio_knowledge::fetch::{self, Removed};
use betterstudio_knowledge::leaks::{Contents, Index};
use betterstudio_knowledge::meaning::{self, Model};
use betterstudio_knowledge::place::Place;
use betterstudio_knowledge::search::Findings;
use betterstudio_knowledge::sources::Sources;
use betterstudio_knowledge::store::{MISSING_WITHOUT_ENGINE_DATA, Manifest, Snapshot, Standing};
use betterstudio_protocol::ErrorCode;
use betterstudio_protocol::ids::escape_invisible;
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

/// `knowledge status`.
pub fn status(out: Output) -> u8 {
    let look = || {
        let place = Place::of_this_user()?;
        let snapshot = place.open_checked()?;
        let mut notes = vec!["Checked: nothing in it is damaged.".to_string()];
        let manifest = snapshot.manifest().clone();
        match manifest.standing() {
            Standing::Expected => {}
            Standing::OutOfDate => notes.push(
                "It is out of date: this BetterStudio pins other commits or reads them in another \
                 way. Run `betterstudio knowledge fetch` in a terminal."
                    .into(),
            ),
            Standing::Wrong => notes.push(
                "It isn't what its commits give, so nothing can be looked up in it. Run \
                 `betterstudio knowledge fetch` in a terminal."
                    .into(),
            ),
        }
        notes.push(by_meaning(&place, &snapshot));
        if !manifest.engine_data {
            notes.extend(added_by_a_person(&place)?);
        }
        Ok((place, Some(manifest), notes))
    };
    finish(out, look().map_err(|err| front(&err)), |found| {
        show(out, KnowledgeCommand::Status, found)
    })
}

/// Whether a search goes by meaning too, and what to run where it doesn't.
fn by_meaning(place: &Place, snapshot: &Snapshot) -> String {
    let standing = meaning::standing(place, &Model::default(), snapshot, &Findings::ours());
    let why = match standing {
        Ok(meaning::Standing::Ready) => {
            return format!(
                "Search by meaning is on. Its model is in {}",
                meaning::folder(place).display()
            );
        }
        Ok(meaning::Standing::NoModel) => "its model isn't on this computer".into(),
        Ok(meaning::Standing::ModelDamaged) => "its model is damaged".into(),
        Ok(meaning::Standing::NotPrepared) => "its model hasn't read this snapshot yet".into(),
        Ok(meaning::Standing::PreparedDamaged) => {
            "what its model made of this snapshot is damaged".into()
        }
        Err(err) => err.to_string(),
    };
    format!(
        "Search by meaning is off: {why}. Searches go by words alone. Run `{}` in a terminal to \
         turn it on.",
        meaning::FETCH_MODEL
    )
}

/// Has the model for the search by meaning read a new snapshot, where a person has fetched it.
/// Without that, searches still go by words, so a failure is only said.
fn prepare_again(out: Output, place: &Place) -> Option<String> {
    if !meaning::has_model(place) {
        return None;
    }
    let mut tell = |step: &str| out.note(step);
    let done = meaning::prepare(place, &Model::default(), &Findings::ours(), &mut tell);
    Some(match done {
        Ok(_) => "Search by meaning is on for it too.".into(),
        Err(err) => {
            let mut say = format!("Search by meaning is off: {err}. Searches go by words alone.");
            if !say.contains(meaning::FETCH_MODEL) {
                say.push_str(&format!(" `{}` tries again.", meaning::FETCH_MODEL));
            }
            say
        }
    })
}

/// `knowledge fetch-model`.
pub fn fetch_model(out: Output) -> u8 {
    let run = || {
        let place = Place::of_this_user()?;
        // There is nothing for the model to read without one.
        let manifest = place.open()?.manifest().clone();
        let model = Model::default();
        let mut tell = |step: &str| out.note(step);
        let fetched = fetch::fetch_model(&place, &model, &CurlAcrossSites, &mut tell)?;
        let prepared = meaning::prepare(&place, &model, &Findings::ours(), &mut tell)?;
        let note = if fetched || prepared {
            "Search by meaning is on"
        } else {
            "Search by meaning was on already"
        };
        let folder = meaning::folder(&place);
        let notes = vec![format!(
            "{note}. Delete {} to search by words alone again.",
            folder.display()
        )];
        Ok((place, Some(manifest), notes))
    };
    finish(out, run().map_err(|err| front(&err)), |found| {
        show(out, KnowledgeCommand::FetchModel, found)
    })
}

/// Files that BetterStudio doesn't delete, because a person put them beside a snapshot. One can
/// be a copy of it, with the engine data in it.
fn added_by_a_person(place: &Place) -> betterstudio_knowledge::error::Result<Option<String>> {
    let files = place.added_by_a_person()?;
    if files.is_empty() {
        return Ok(None);
    }
    let mut lines = vec![
        "BetterStudio didn't make these files, so it left them. If one is a copy of the snapshot, \
         it can still have the engine data in it, so delete it yourself:"
            .to_string(),
    ];
    lines.extend(files.iter().map(|file| format!("  {}", file.display())));
    Ok(Some(lines.join("\n")))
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
        notes.extend(prepare_again(out, &place));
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
            Removed::Done(manifest) => {
                let note = "Removed all engine data from the snapshot.";
                if meaning::has_model(&place) {
                    // The rest takes minutes, and somebody may stop it.
                    out.note(note);
                }
                (Some(manifest), note)
            }
        };
        let mut notes = vec![note.to_string(), "Later fetches leave it out too.".into()];
        notes.extend(added_by_a_person(&place)?);
        if manifest.is_some() {
            notes.extend(prepare_again(out, &place));
        }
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
