//! Read-only Git status (decision 0009 rule 10; roadmap 1.6 plan, Phase 3.4). Every test name
//! starts with `git_` so the phase's command selects them.
//!
//! The tests make their own repositories with `git init`. If `git` isn't installed they fail on CI
//! (the `CI` variable set; CI's Windows and macOS images have it), and locally say so and return.

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;

use betterstudio_adapter_filesystem::{Git, GitReport, GitState, GitUnavailable};
use support::write;

/// Runs the test's own `git` (not the crate's) to build a repository.
fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args([
            "-c",
            "user.name=BetterStudio Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.autocrlf=false",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .expect("run git");
    assert!(out.status.success(), "git {args:?} failed");
    String::from_utf8(out.stdout).unwrap()
}

/// Whether `git` can run. Every CI runner has it, so on CI (the `CI` variable set, as GitHub
/// Actions sets it) a missing `git` fails the test instead of skipping it; only a local run
/// without `git` skips, and says so.
fn have_git() -> bool {
    let found = Command::new("git").arg("--version").output().is_ok();
    if !found {
        assert!(
            std::env::var_os("CI").is_none(),
            "`git` isn't installed, but CI is set: every CI runner has git, so this test must run"
        );
        eprintln!("SKIPPED: `git` isn't installed on this machine (not on CI, so not a failure)");
    }
    found
}

fn init(dir: &Path) {
    git(dir, &["init", "-q"]);
}

fn strings(paths: &[&str]) -> Vec<String> {
    paths.iter().map(|p| p.to_string()).collect()
}

#[tokio::test]
async fn git_reports_each_state_and_head() {
    if !have_git() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    init(root);
    write(root, ".gitignore", "Ignored.luau\n");
    write(root, "src/Tracked.luau", "return 1\n");
    write(root, "src/Modified.luau", "return 1\n");
    write(root, "src/With space.luau", "return 1\n");
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "-m", "first"]);
    write(root, "src/Modified.luau", "return 2\n");
    write(root, "src/New.luau", "return 3\n");
    write(root, "src/Ignored.luau", "return 4\n");
    write(root, "src/Staged.luau", "return 5\n");
    git(root, &["add", "src/Staged.luau"]);
    write(root, "src/Zé Door.server.luau", "print(1)\n");
    let head = git(root, &["rev-parse", "HEAD"]).trim().to_string();

    let index_before = fs::read(root.join(".git").join("index")).unwrap();
    let paths = strings(&[
        "src/Tracked.luau",
        "src/Modified.luau",
        "src/With space.luau",
        "src/New.luau",
        "src/Ignored.luau",
        "src/Staged.luau",
        "src/Zé Door.server.luau",
        "src/Absent.luau",
    ]);
    let report = Git::new().report(root, &paths).await;
    let expected: BTreeMap<String, GitState> = [
        ("src/Tracked.luau", GitState::Tracked),
        ("src/Modified.luau", GitState::Modified),
        ("src/With space.luau", GitState::Tracked),
        ("src/New.luau", GitState::Untracked),
        ("src/Ignored.luau", GitState::Ignored),
        ("src/Staged.luau", GitState::Modified),
        ("src/Zé Door.server.luau", GitState::Untracked),
    ]
    .into_iter()
    .map(|(p, s)| (p.to_string(), s))
    .collect();
    assert_eq!(
        report,
        GitReport::Available {
            head: Some(head),
            files: expected
        }
    );
    // Nothing was written: GIT_OPTIONAL_LOCKS=0 stops the index refresh.
    assert_eq!(
        fs::read(root.join(".git").join("index")).unwrap(),
        index_before
    );
    assert!(!root.join(".git").join("index.lock").exists());
}

#[tokio::test]
async fn git_ignores_a_repository_set_to_hide_untracked_files() {
    if !have_git() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    init(root);
    // `git` refuses `--ignored=matching` with this setting unless `--untracked-files` is given.
    git(root, &["config", "status.showUntrackedFiles", "no"]);
    write(root, ".gitignore", "Ignored.luau\n");
    write(root, "src/Tracked.luau", "return 1\n");
    write(root, "src/Modified.luau", "return 1\n");
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "-m", "first"]);
    write(root, "src/Modified.luau", "return 2\n");
    write(root, "src/New.luau", "return 3\n");
    write(root, "src/Ignored.luau", "return 4\n");
    let head = git(root, &["rev-parse", "HEAD"]).trim().to_string();

    let paths = strings(&[
        "src/Tracked.luau",
        "src/Modified.luau",
        "src/New.luau",
        "src/Ignored.luau",
    ]);
    let report = Git::new().report(root, &paths).await;
    let expected: BTreeMap<String, GitState> = [
        ("src/Tracked.luau", GitState::Tracked),
        ("src/Modified.luau", GitState::Modified),
        ("src/New.luau", GitState::Untracked),
        ("src/Ignored.luau", GitState::Ignored),
    ]
    .into_iter()
    .map(|(p, s)| (p.to_string(), s))
    .collect();
    assert_eq!(
        report,
        GitReport::Available {
            head: Some(head),
            files: expected
        }
    );
}

#[tokio::test]
async fn git_maps_paths_when_the_project_folder_is_below_the_repository_root() {
    if !have_git() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    init(root);
    let game = root.join("games").join("door game");
    write(&game, "src/A.luau", "return 1\n");
    write(root, "other/B.luau", "return 1\n");
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "-m", "first"]);
    write(&game, "src/A.luau", "return 2\n");
    write(&game, "src/New/C.luau", "return 3\n");
    let report = Git::new()
        .report(&game, &strings(&["src/A.luau", "src/New/C.luau"]))
        .await;
    let GitReport::Available { head, files } = report else {
        panic!("{report:?}");
    };
    assert!(head.is_some());
    assert_eq!(files["src/A.luau"], GitState::Modified);
    assert_eq!(files["src/New/C.luau"], GitState::Untracked);
}

#[tokio::test]
async fn git_repository_with_no_commit_yet() {
    if !have_git() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    init(dir.path());
    write(dir.path(), "A.luau", "return 1\n");
    let report = Git::new().report(dir.path(), &strings(&["A.luau"])).await;
    assert_eq!(
        report,
        GitReport::Available {
            head: None,
            files: [("A.luau".to_string(), GitState::Untracked)].into()
        }
    );
}

#[tokio::test]
async fn git_folder_that_isnt_a_repository() {
    if !have_git() {
        return;
    }
    // The runner's temporary folder isn't inside a repository.
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "A.luau", "return 1\n");
    let report = Git::new().report(dir.path(), &strings(&["A.luau"])).await;
    assert_eq!(
        report,
        GitReport::NotAvailable {
            reason: GitUnavailable::NotARepository
        }
    );
}

#[tokio::test]
async fn git_missing_from_path() {
    let dir = tempfile::tempdir().unwrap();
    let report = Git::new()
        .with_program("betterstudio-test-no-such-git")
        .report(dir.path(), &strings(&["A.luau"]))
        .await;
    assert_eq!(
        report,
        GitReport::NotAvailable {
            reason: GitUnavailable::GitMissing
        }
    );
}

#[tokio::test]
async fn git_report_with_no_paths_reads_only_head() {
    if !have_git() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    init(dir.path());
    write(dir.path(), "A.luau", "return 1\n");
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-q", "-m", "first"]);
    let report = Git::new().report(dir.path(), &[]).await;
    let GitReport::Available { head, files } = report else {
        panic!("{report:?}");
    };
    assert!(head.is_some());
    assert!(files.is_empty());
}

/// A stand-in `git` that records its process ID and then hangs or floods its output. Unix only:
/// it is a shell script, which Windows can't start by name.
#[cfg(unix)]
mod stand_in {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use betterstudio_toolkit::process::{LONGEST_TURN, one_at_a_time};

    fn script(dir: &Path, body: &str) -> (PathBuf, PathBuf) {
        let pid_file = dir.join("pid");
        let program = dir.join("fake-git");
        fs::write(
            &program,
            format!("#!/bin/sh\necho $$ > '{}'\n{body}\n", pid_file.display()),
        )
        .unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        (program, pid_file)
    }

    /// Whether the process is gone (killed and waited for, so not even a zombie is left).
    fn gone(pid_file: &Path) -> bool {
        let pid = fs::read_to_string(pid_file).expect("the stand-in recorded its pid");
        let alive = Command::new("kill")
            .args(["-0", pid.trim()])
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success();
        !alive
    }

    #[tokio::test]
    async fn git_timeout_kills_and_waits_for_the_child() {
        let dir = tempfile::tempdir().unwrap();
        let (program, pid_file) = script(dir.path(), "exec sleep 30");
        let started = Instant::now();
        let report = Git::new()
            .with_program(&program)
            .with_timeout(Duration::from_millis(1500))
            .report(dir.path(), &strings(&["A.luau"]))
            .await;
        assert_eq!(
            report,
            GitReport::NotAvailable {
                reason: GitUnavailable::Timeout
            }
        );
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(gone(&pid_file), "the timed-out child is still running");
    }

    /// On macOS it could keep the pipe of a program that starts just then.
    #[tokio::test]
    async fn git_starts_only_when_nothing_else_does() {
        let dir = tempfile::tempdir().unwrap();
        let (program, pid_file) = script(dir.path(), "");
        let started = pid_file.clone();
        let (begun, wait) = std::sync::mpsc::channel();
        let other = std::thread::spawn(move || {
            let since = Instant::now();
            one_at_a_time(|| {
                begun.send(()).unwrap();
                std::thread::sleep(LONGEST_TURN / 4);
                // Unless this thread was held up for so long that its turn was over.
                started.exists() && since.elapsed() < LONGEST_TURN
            })
        });
        wait.recv().unwrap();
        Git::new()
            .with_program(&program)
            .report(dir.path(), &strings(&["A.luau"]))
            .await;
        assert!(!other.join().unwrap(), "it started during another start");
        assert!(pid_file.exists(), "it writes that it started");
    }

    #[tokio::test]
    async fn git_output_over_the_cap_kills_and_waits_for_the_child() {
        let dir = tempfile::tempdir().unwrap();
        let (program, pid_file) = script(dir.path(), "exec yes");
        let report = Git::new()
            .with_program(&program)
            .report(dir.path(), &strings(&["A.luau"]))
            .await;
        assert_eq!(
            report,
            GitReport::NotAvailable {
                reason: GitUnavailable::OutputTooLarge
            }
        );
        assert!(gone(&pid_file), "the flooding child is still running");
    }

    #[tokio::test]
    async fn git_unparseable_output_is_not_available() {
        let dir = tempfile::tempdir().unwrap();
        let (program, _) = script(dir.path(), "echo 'not what git prints'\necho more");
        let report = Git::new()
            .with_program(&program)
            .report(dir.path(), &strings(&["A.luau"]))
            .await;
        assert_eq!(
            report,
            GitReport::NotAvailable {
                reason: GitUnavailable::Unparseable
            }
        );
    }
}
