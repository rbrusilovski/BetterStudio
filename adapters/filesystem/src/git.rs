//! Each script file's Git state and the repository's `HEAD`, from the person's `git`, read-only
//! (decision 0009 rule 10).
//!
//! Two fixed argument lists, [`REV_PARSE_ARGS`] and [`STATUS_ARGS`] (the files to ask about go
//! after `--`), are the only Git commands BetterStudio runs. Each runs as a child process with no
//! shell, the project folder as working directory, stdin closed, stderr discarded,
//! `GIT_OPTIONAL_LOCKS=0` (no index refresh written), `GIT_TERMINAL_PROMPT=0`,
//! `GIT_LITERAL_PATHSPECS=1` (a file name is never read as a pathspec pattern), a
//! [`TIMEOUT`] after which it is killed and waited for, and an [`OUTPUT_CAP`]. `-c
//! core.fsmonitor=false` stops a repository's own `.git/config` from naming a program for
//! `git status` to run, since the repository is untrusted (spec §13.6). Anything that goes wrong
//! is [`GitReport::NotAvailable`], never an error that stops the caller.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use betterstudio_toolkit::process::one_at_a_time;
use tokio::io::AsyncReadExt;
use tokio::process::{Child, Command};

use crate::roots::path_key;

/// `git rev-parse`: prints the project folder's path below the repository root (a line, empty
/// at the root), then `HEAD`'s commit, or nothing (exit 1) when the repository has no commit
/// yet. The prefix maps `git status`' repository-relative paths back to the project folder.
pub const REV_PARSE_ARGS: [&str; 7] = [
    "-c",
    "core.fsmonitor=false",
    "rev-parse",
    "--show-prefix",
    "--verify",
    "--quiet",
    "HEAD",
];

/// `git status`, machine-readable and NUL-separated, listing untracked and ignored files too; the
/// files to ask about follow. `--untracked-files=all` overrides a repository's or the person's
/// `status.showUntrackedFiles=no`, which `git` refuses to combine with `--ignored=matching`.
pub const STATUS_ARGS: [&str; 8] = [
    "-c",
    "core.fsmonitor=false",
    "status",
    "--porcelain=v2",
    "-z",
    "--untracked-files=all",
    "--ignored=matching",
    "--",
];

/// How long one `git` run may take before it is killed.
pub const TIMEOUT: Duration = Duration::from_secs(5);

/// The most output one `git` run may print; more and it is killed.
pub const OUTPUT_CAP: usize = 1024 * 1024;

/// Paths per `git status` run are capped at this many bytes, to stay well inside Windows' command
/// line limit; more paths take more runs.
const MAX_PATH_BYTES_PER_RUN: usize = 16 * 1024;

/// Environment variables that would point `git` at another repository, index or configuration.
/// The daemon's environment is the person's, but the project folder decides the repository.
const CLEARED_ENV: &[&str] = &[
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_NAMESPACE",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
];

/// One file's Git state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitState {
    /// In the repository with no change.
    Tracked,
    /// Any staged or unstaged change, a new file added to the index included.
    Modified,
    /// Not in the repository and not ignored.
    Untracked,
    /// Ignored by a `.gitignore` or exclude rule.
    Ignored,
}

impl GitState {
    /// `tracked`, `modified`, `untracked` or `ignored`.
    pub fn as_str(self) -> &'static str {
        match self {
            GitState::Tracked => "tracked",
            GitState::Modified => "modified",
            GitState::Untracked => "untracked",
            GitState::Ignored => "ignored",
        }
    }
}

/// Why Git's answer isn't available.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitUnavailable {
    /// No `git` program was found.
    GitMissing,
    /// The project folder isn't in a repository Git will read (or Git refused it).
    NotARepository,
    /// A run took longer than [`TIMEOUT`].
    Timeout,
    /// A run printed more than [`OUTPUT_CAP`].
    OutputTooLarge,
    /// The output didn't parse.
    Unparseable,
    /// `git` failed another way.
    Failed,
}

impl GitUnavailable {
    /// A short snake_case name.
    pub fn as_str(self) -> &'static str {
        match self {
            GitUnavailable::GitMissing => "git_missing",
            GitUnavailable::NotARepository => "not_a_repository",
            GitUnavailable::Timeout => "timeout",
            GitUnavailable::OutputTooLarge => "output_too_large",
            GitUnavailable::Unparseable => "unparseable",
            GitUnavailable::Failed => "git_failed",
        }
    }
}

/// What Git says about a project's files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitReport {
    /// Git answered.
    Available {
        /// `HEAD`'s commit, or `None` when the repository has none yet.
        head: Option<String>,
        /// Each asked-about file that exists or that Git lists, by its path relative to the
        /// project folder (with `/`).
        files: BTreeMap<String, GitState>,
    },
    /// Git didn't; every Git field is `not_available` with this reason.
    NotAvailable {
        /// Why.
        reason: GitUnavailable,
    },
}

/// Runs the read-only Git commands.
#[derive(Debug, Clone)]
pub struct Git {
    program: OsString,
    timeout: Duration,
}

impl Default for Git {
    fn default() -> Self {
        Self::new()
    }
}

impl Git {
    /// `git` from `PATH` (it is the person's tool), with the standard timeout.
    pub fn new() -> Self {
        Self {
            program: OsString::from("git"),
            timeout: TIMEOUT,
        }
    }

    /// Test-only: run another program in place of `git`.
    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn with_program(mut self, program: impl Into<OsString>) -> Self {
        self.program = program.into();
        self
    }

    /// Test-only: a shorter timeout.
    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// `HEAD` and the Git state of each of `paths` (relative to `project_folder`, with `/`).
    pub async fn report(&self, project_folder: &Path, paths: &[String]) -> GitReport {
        match self.try_report(project_folder, paths).await {
            Ok(report) => report,
            Err(reason) => GitReport::NotAvailable { reason },
        }
    }

    async fn try_report(
        &self,
        project_folder: &Path,
        paths: &[String],
    ) -> Result<GitReport, GitUnavailable> {
        let (code, out) = self
            .run(project_folder, REV_PARSE_ARGS.iter().map(OsString::from))
            .await?;
        let (prefix, head) = parse_rev_parse(code, &out)?;
        let mut listed: Vec<(String, GitState)> = Vec::new();
        for chunk in chunks(paths) {
            let args = STATUS_ARGS
                .iter()
                .map(OsString::from)
                .chain(chunk.iter().map(OsString::from));
            let (code, out) = self.run(project_folder, args).await?;
            match code {
                Some(0) => {}
                Some(128) => return Err(GitUnavailable::NotARepository),
                _ => return Err(GitUnavailable::Failed),
            }
            listed.extend(parse_status(&out)?);
        }
        let mut files = BTreeMap::new();
        for path in paths {
            let state = state_of(&prefix, path, &listed).or_else(|| {
                project_folder
                    .join(path)
                    .symlink_metadata()
                    .is_ok()
                    .then_some(GitState::Tracked)
            });
            if let Some(state) = state {
                files.insert(path.clone(), state);
            }
        }
        Ok(GitReport::Available { head, files })
    }

    /// Runs `git` with `args`: returns its exit code and stdout, or why it couldn't be read. The
    /// child is always waited for, also when it is killed.
    async fn run(
        &self,
        cwd: &Path,
        args: impl IntoIterator<Item = OsString>,
    ) -> Result<(Option<i32>, Vec<u8>), GitUnavailable> {
        let mut command = Command::new(&self.program);
        command
            .args(args)
            .current_dir(cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_LITERAL_PATHSPECS", "1")
            .kill_on_drop(true);
        for name in CLEARED_ENV {
            command.env_remove(name);
        }
        let mut child = match one_at_a_time(|| command.spawn()) {
            Ok(child) => child,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                return Err(GitUnavailable::GitMissing);
            }
            Err(_) => return Err(GitUnavailable::Failed),
        };
        let started = Instant::now();
        let mut stdout = child.stdout.take().expect("stdout is piped");
        let read = tokio::time::timeout(self.timeout, read_capped(&mut stdout, OUTPUT_CAP)).await;
        drop(stdout);
        let out = match read {
            Err(_) => {
                kill_and_wait(&mut child).await;
                return Err(GitUnavailable::Timeout);
            }
            Ok(Err(_)) => {
                kill_and_wait(&mut child).await;
                return Err(GitUnavailable::Failed);
            }
            Ok(Ok(None)) => {
                kill_and_wait(&mut child).await;
                return Err(GitUnavailable::OutputTooLarge);
            }
            Ok(Ok(Some(out))) => out,
        };
        let left = self.timeout.saturating_sub(started.elapsed());
        match tokio::time::timeout(left, child.wait()).await {
            Ok(Ok(status)) => Ok((status.code(), out)),
            Ok(Err(_)) => {
                kill_and_wait(&mut child).await;
                Err(GitUnavailable::Failed)
            }
            Err(_) => {
                kill_and_wait(&mut child).await;
                Err(GitUnavailable::Timeout)
            }
        }
    }
}

/// Kills the child and waits for it, so nothing is left running.
async fn kill_and_wait(child: &mut Child) {
    let _ = child.start_kill();
    let _ = child.wait().await;
}

/// Reads to the end, or returns `None` once more than `cap` bytes arrive.
async fn read_capped(
    reader: &mut (impl AsyncReadExt + Unpin),
    cap: usize,
) -> io::Result<Option<Vec<u8>>> {
    let mut out = Vec::new();
    let mut buffer = [0u8; 8192];
    loop {
        let n = reader.read(&mut buffer).await?;
        if n == 0 {
            return Ok(Some(out));
        }
        if out.len() + n > cap {
            return Ok(None);
        }
        out.extend_from_slice(&buffer[..n]);
    }
}

/// Splits `paths` into runs whose total length stays under the per-run cap.
fn chunks(paths: &[String]) -> Vec<&[String]> {
    let mut out = Vec::new();
    let (mut start, mut bytes) = (0, 0);
    for (i, path) in paths.iter().enumerate() {
        if i > start && bytes + path.len() + 1 > MAX_PATH_BYTES_PER_RUN {
            out.push(&paths[start..i]);
            (start, bytes) = (i, 0);
        }
        bytes += path.len() + 1;
    }
    if start < paths.len() {
        out.push(&paths[start..]);
    }
    out
}

/// The prefix line and `HEAD` from [`REV_PARSE_ARGS`]' output.
pub(crate) fn parse_rev_parse(
    code: Option<i32>,
    out: &[u8],
) -> Result<(String, Option<String>), GitUnavailable> {
    let text = std::str::from_utf8(out).map_err(|_| GitUnavailable::Unparseable)?;
    let mut lines = text.split('\n');
    match code {
        Some(0) | Some(1) => {}
        Some(128) => return Err(GitUnavailable::NotARepository),
        _ => return Err(GitUnavailable::Failed),
    }
    let prefix = lines.next().ok_or(GitUnavailable::Unparseable)?.to_string();
    let head = lines.next().filter(|line| !line.is_empty());
    let head = match (code, head) {
        (Some(0), Some(head)) if is_commit_id(head) => Some(head.to_string()),
        // No commit yet: `--verify --quiet` prints nothing for HEAD and exits 1.
        (Some(1), None) => None,
        _ => return Err(GitUnavailable::Unparseable),
    };
    Ok((prefix, head))
}

/// A SHA-1 or SHA-256 commit ID in lowercase hex.
fn is_commit_id(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The entries of `git status --porcelain=v2 -z` output, with paths relative to the repository
/// root (a folder ends in `/`).
pub(crate) fn parse_status(out: &[u8]) -> Result<Vec<(String, GitState)>, GitUnavailable> {
    let mut entries = Vec::new();
    let mut records = out.split(|&b| b == 0);
    while let Some(record) = records.next() {
        if record.is_empty() {
            continue;
        }
        let (kind, rest) = record.split_at(1);
        let path_at = |fields: usize| -> Result<&[u8], GitUnavailable> {
            rest.splitn(fields + 1, |&b| b == b' ')
                .nth(fields)
                .filter(|path| !path.is_empty())
                .ok_or(GitUnavailable::Unparseable)
        };
        let (path, state) = match kind {
            // `1 XY sub mH mI mW hH hI path`
            b"1" => (path_at(8)?, GitState::Modified),
            // `2 XY sub mH mI mW hH hI Xscore path`, then the original path as its own record.
            b"2" => {
                records
                    .next()
                    .filter(|orig| !orig.is_empty())
                    .ok_or(GitUnavailable::Unparseable)?;
                (path_at(9)?, GitState::Modified)
            }
            // `u XY sub m1 m2 m3 mW h1 h2 h3 path`
            b"u" => (path_at(10)?, GitState::Modified),
            b"?" => (path_at(1)?, GitState::Untracked),
            b"!" => (path_at(1)?, GitState::Ignored),
            b"#" => continue,
            _ => return Err(GitUnavailable::Unparseable),
        };
        // A name that isn't UTF-8 can't be one BetterStudio asked about.
        if let Ok(path) = std::str::from_utf8(path) {
            entries.push((path.to_string(), state));
        }
    }
    Ok(entries)
}

/// The state Git listed for `path` (relative to the project folder), directly or through a
/// listed folder holding it.
fn state_of(prefix: &str, path: &str, listed: &[(String, GitState)]) -> Option<GitState> {
    let full = path_key(&format!("{prefix}{path}"));
    listed
        .iter()
        .find(|(entry, _)| path_key(entry) == full)
        .or_else(|| {
            listed
                .iter()
                .find(|(entry, _)| entry.ends_with('/') && full.starts_with(&path_key(entry)))
        })
        .map(|(_, state)| *state)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_parses_every_record_kind() {
        let out = b"1 .M N... 100644 100644 100644 aaa bbb src/Mod.luau\0\
2 R. N... 100644 100644 100644 aaa bbb R100 src/New name.luau\0src/Old.luau\0\
u UU N... 100644 100644 100644 100644 aaa bbb ccc src/Conflict.luau\0\
? src/Zs\xc3\xa9 file.luau\0\
! build/\0\
# branch.oid abc\0";
        assert_eq!(
            parse_status(out).unwrap(),
            vec![
                ("src/Mod.luau".to_string(), GitState::Modified),
                ("src/New name.luau".to_string(), GitState::Modified),
                ("src/Conflict.luau".to_string(), GitState::Modified),
                ("src/Zsé file.luau".to_string(), GitState::Untracked),
                ("build/".to_string(), GitState::Ignored),
            ]
        );
        assert_eq!(
            parse_status(b"1 .M short\0"),
            Err(GitUnavailable::Unparseable)
        );
        assert_eq!(parse_status(b"x what\0"), Err(GitUnavailable::Unparseable));
        assert_eq!(
            parse_status(b"2 R. N... 1 1 1 a b R100 only\0"),
            Err(GitUnavailable::Unparseable)
        );
    }

    #[test]
    fn git_maps_repository_paths_back_through_the_prefix() {
        let listed = vec![
            ("game/src/A.luau".to_string(), GitState::Modified),
            ("game/new/".to_string(), GitState::Untracked),
        ];
        assert_eq!(
            state_of("game/", "src/A.luau", &listed),
            Some(GitState::Modified)
        );
        assert_eq!(
            state_of("game/", "new/deep/B.luau", &listed),
            Some(GitState::Untracked)
        );
        assert_eq!(state_of("game/", "src/C.luau", &listed), None);
        assert_eq!(
            state_of("", "game/src/A.luau", &listed),
            Some(GitState::Modified)
        );
    }

    #[test]
    fn git_parses_rev_parse() {
        let head = "2e7ee93a652c31d8110e3be8b5a8137bb3ff8889";
        assert_eq!(
            parse_rev_parse(Some(0), format!("\n{head}\n").as_bytes()),
            Ok((String::new(), Some(head.to_string())))
        );
        assert_eq!(
            parse_rev_parse(Some(0), format!("game/\n{head}\n").as_bytes()),
            Ok(("game/".to_string(), Some(head.to_string())))
        );
        assert_eq!(
            parse_rev_parse(Some(1), b"game/\n"),
            Ok(("game/".to_string(), None))
        );
        assert_eq!(
            parse_rev_parse(Some(128), b""),
            Err(GitUnavailable::NotARepository)
        );
        assert_eq!(
            parse_rev_parse(Some(0), b"\nnot-a-commit\n"),
            Err(GitUnavailable::Unparseable)
        );
        assert_eq!(parse_rev_parse(None, b""), Err(GitUnavailable::Failed));
    }

    #[test]
    fn git_splits_long_path_lists_into_runs() {
        let paths: Vec<String> = (0..2000)
            .map(|i| format!("src/folder/Script{i}.luau"))
            .collect();
        let runs = chunks(&paths);
        assert!(runs.len() > 1);
        assert_eq!(runs.iter().map(|r| r.len()).sum::<usize>(), paths.len());
        for run in &runs {
            let bytes: usize = run.iter().map(|p| p.len() + 1).sum();
            assert!(bytes <= MAX_PATH_BYTES_PER_RUN);
        }
        assert!(chunks(&[]).is_empty());
    }
}
