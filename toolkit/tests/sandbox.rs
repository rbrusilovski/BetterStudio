//! macOS's own sandbox, with the stubborn program in Blender's place: when it must not start. What it holds
//! back is tested with a real Blender, in `core/tests/blender_sandbox.rs`.
#![cfg(target_os = "macos")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use betterstudio_toolkit::blender::sandbox::{NotStarted, Sandbox, SandboxLabel};
use betterstudio_toolkit::blender::{Ran, script};
use betterstudio_toolkit::process::{Limits, Stop};

const STUBBORN: &str = env!("CARGO_BIN_EXE_betterstudio-toolkit-stubborn");

/// Set for the copy of a test that runs in another sandbox.
const INSIDE: &str = "BETTERSTUDIO_TEST_INSIDE";

fn run(program: &Path) -> Result<Ran, NotStarted> {
    let limits = Limits {
        ends: Instant::now() + Duration::from_secs(20),
        stdout_bytes: 1000,
        memory_bytes: None,
    };
    let sandbox = Sandbox::of_this_system();
    script("")
        .unwrap()
        .run(program, sandbox, limits, &Stop::default())
}

/// The stubborn program as an app's own, in `folder`. It doesn't know what Blender is told, says so on
/// stderr alone, and fails.
fn in_an_app(folder: &Path) -> PathBuf {
    let program = folder.join("Tést 1.app/Contents/MacOS/Blender");
    fs::create_dir_all(program.parent().unwrap()).unwrap();
    fs::copy(STUBBORN, &program).unwrap();
    program
}

fn refused(program: &Path) -> (String, String) {
    match run(program) {
        Err(NotStarted::Sandbox { why, fix }) => (why, fix),
        ran => panic!("{ran:?}"),
    }
}

#[test]
fn a_program_that_isnt_in_an_app_isnt_started() {
    let (why, fix) = refused(Path::new(STUBBORN));
    assert!(why.contains("isn't in an app"), "{why}");
    assert!(fix.contains("betterstudio blender use"), "{fix}");
    refused(Path::new("/nowhere"));
}

/// It was started, so nobody may say that it wasn't.
#[test]
fn a_blender_that_ends_without_a_word_isnt_the_files_fault() {
    let folder = tempfile::tempdir().unwrap();
    let ran = run(&in_an_app(folder.path())).unwrap();
    assert_eq!(ran.sandbox, SandboxLabel::NOT_CONFIRMED, "{ran:?}");
    assert!(ran.never_opened_the_file(), "{ran:?}");
    assert!(ran.finished.stdout.is_empty() && !ran.finished.stderr.is_empty());
}

/// Such as that of an agent, from which it started the daemon.
#[test]
fn it_isnt_run_without_the_sandbox_when_that_cant_start() {
    if std::env::var_os(INSIDE).is_some() {
        let folder = tempfile::tempdir().unwrap();
        let (why, fix) = refused(&in_an_app(folder.path()));
        assert!(why.contains("sandbox_apply"), "{why}");
        assert!(fix.contains("daemon stop"), "{fix}");
        return;
    }
    let name = "it_isnt_run_without_the_sandbox_when_that_cant_start";
    let inside = Command::new("/usr/bin/sandbox-exec")
        .args(["-p", "(version 1)(allow default)(deny nvram*)"])
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture"])
        .env(INSIDE, "1")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&inside.stdout);
    assert!(inside.status.success(), "{inside:?}");
    assert!(said.contains("1 passed"), "{said}");
}
