//! Blender, for the tools that need it: which one runs, and how it is started (spec §19.1, §20).
//!
//! **The person at the computer decides which Blender runs.** It is the program they chose with
//! `betterstudio blender use`, kept in their home folder ([`choice_file`]). Without a choice, it is
//! one installed in the usual place for their system ([`installed`]). `PATH`, an agent's input and a
//! project's files have no say. The caller also refuses a program inside a project, because an agent
//! can change that one.
//!
//! **A `.blend` file can carry Python, and none of it runs.** [`script`] starts Blender with a file's
//! scripts off, and the scripts here open files with them off as well.
//!
//! **Opening a `.blend` file does more than that**: Blender follows its paths, and deletes and writes
//! where its simulations say. So Blender never gets the file, only the clean copy that
//! [`crate::blend`] makes of it.
//!
//! **A file could still break Blender itself.** So [`Script::run`] runs it in the system's [`sandbox`],
//! where there is one, and what it leaves in its folder is read and deleted without following any link.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tempfile::TempDir;

use crate::process::{self, Ended, Finished, Limits, Stop, ended_by_a_signal};
use sandbox::{Checked, NotStarted, Planted, Sandbox, SandboxLabel};

mod folder;
pub mod sandbox;

/// The oldest Blender the tools work with, as major and minor. It is the oldest they are tested
/// with, and the one that made the test files in `fixtures/blender`.
pub const OLDEST: (u32, u32) = (5, 2);

/// The script `mesh.inspect` runs.
pub const MESH_INSPECT: &str = include_str!("mesh_inspect.py");

/// The name of the script in the folder it runs in.
const SCRIPT: &str = "script.py";

/// The file that holds the person's choice, in the home folder `home`.
pub fn choice_file(home: &Path) -> PathBuf {
    home.join(".betterstudio").join("blender.json")
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    program: PathBuf,
}

/// The program the person chose, or `None` if they chose none. A choice that can't be read is an
/// error, never "none": another Blender must not run in its place.
pub fn read_choice(file: &Path) -> io::Result<Option<PathBuf>> {
    let text = match fs::read(file) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    let choice: Choice = serde_json::from_slice(&text).map_err(io::Error::other)?;
    if !choice.program.is_absolute() {
        return Err(io::Error::other("the program isn't a whole path"));
    }
    Ok(Some(choice.program))
}

/// Saves the person's choice. Only for a command the person runs.
pub fn write_choice(file: &Path, program: &Path) -> io::Result<()> {
    let folder = file
        .parent()
        .ok_or_else(|| io::Error::other("it has no folder"))?;
    fs::create_dir_all(folder)?;
    let choice = Choice {
        program: program.to_path_buf(),
    };
    let mut temp = tempfile::NamedTempFile::new_in(folder)?;
    serde_json::to_writer_pretty(&mut temp, &choice)?;
    temp.persist(file)?;
    Ok(())
}

/// The program `given` means: itself, or the one inside it if it is Blender's folder or, on macOS,
/// its app.
pub fn program_in(given: &Path) -> PathBuf {
    let inside = if cfg!(windows) {
        "blender.exe"
    } else if cfg!(target_os = "macos") {
        "Contents/MacOS/Blender"
    } else {
        "blender"
    };
    if given.is_dir() {
        given.join(inside)
    } else {
        given.to_path_buf()
    }
}

/// The Blenders installed in the usual places for this system.
pub fn installed() -> Vec<PathBuf> {
    let folders: Vec<(PathBuf, &str)> = if cfg!(windows) {
        // Written out, not read from the environment. Only an administrator can write there.
        vec![(r"C:\Program Files\Blender Foundation".into(), "Blender")]
    } else if cfg!(target_os = "macos") {
        vec![("/Applications".into(), "Blender")]
    } else {
        vec![("/opt".into(), "blender")]
    };
    let mut found: Vec<PathBuf> = folders
        .iter()
        .flat_map(|(folder, name)| inside(folder, name))
        .collect();
    if cfg!(target_os = "linux") {
        found.extend(["/usr/bin/blender".into(), "/usr/local/bin/blender".into()]);
    }
    found.retain(|program| program.is_file());
    found
}

/// The programs in the folders in `folder` whose names start with `name`, in order of name.
fn inside(folder: &Path, name: &str) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(name))
        .map(|entry| program_in(&entry.path()))
        .collect();
    found.sort();
    found
}

/// Which Blender a program is.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    /// Major, minor and patch.
    pub number: (u32, u32, u32),
    /// Its version and build, such as `5.2.5 LTS (5f2fd03c4701)`. Two builds of one version differ.
    pub name: String,
}

impl Version {
    /// Whether the tools work with it.
    pub fn is_supported(&self) -> bool {
        (self.number.0, self.number.1) >= OLDEST
    }
}

/// The command that asks a program for its version; [`parse_version`] reads what it says.
pub fn version(program: &Path) -> Command {
    let mut command = Command::new(program);
    command.arg("--version");
    command
}

/// Reads what [`version`]'s command wrote to stdout. `None` if it isn't Blender's.
pub fn parse_version(said: &[u8]) -> Option<Version> {
    let said = String::from_utf8_lossy(said);
    let name = said
        .lines()
        .find_map(|line| line.strip_prefix("Blender "))?
        .trim();
    let mut parts = name.split([' ', '.']).map(|part| part.parse::<u32>().ok());
    let number = (
        parts.next()??,
        parts.next()??,
        parts.next().flatten().unwrap_or(0),
    );
    let build = said
        .lines()
        .find_map(|line| line.trim().strip_prefix("build hash:"))
        .map(str::trim);
    let name = match build {
        Some(build) => format!("{name} ({build})"),
        None => name.to_string(),
    };
    Some(Version { number, name })
}

/// One run of a script in Blender: a private folder that holds the script, what it is asked, the
/// files it is to read and what it found. The folder goes when this is dropped, with anything Blender left in it.
/// It stays if a Blender that a file has taken over made it one that can't be deleted. In macOS's sandbox it
/// can't do that; on Windows it can.
#[derive(Debug)]
pub struct Script {
    folder: TempDir,
}

impl Drop for Script {
    fn drop(&mut self) {
        self.folder.disable_cleanup(true);
        let _ = folder::remove(self.folder.path());
    }
}

/// A run of a [`Script`] that has ended.
#[derive(Debug)]
pub struct Ran {
    pub finished: Finished,
    /// Whether it was in a sandbox. With [`SandboxLabel::NOT_CONFIRMED`] nothing it left counts.
    pub sandbox: SandboxLabel,
    /// What was seen of the sandbox. `None` when there was none.
    pub checked: Option<Checked>,
}

impl Ran {
    /// Whether it is certain that Blender ended before it opened the file: it ended by itself, all that it
    /// printed came through, and the check's word isn't in it. The check prints that first, and nothing can
    /// take it back. A signal that others send says nothing for certain, so that doesn't count.
    pub fn never_opened_the_file(&self) -> bool {
        self.checked == Some(Checked::Unknown)
            && self.finished.all_gone
            && matches!(self.finished.ended, Ended::Exited(status) if ended_by_a_signal(status).is_none())
    }
}

/// A new folder that nobody else may read, for copies of a person's files. It goes when it is dropped.
/// On Windows and macOS its place, the person's own temporary folder, sees to it that it is private.
/// On Linux that folder is everyone's.
pub fn private_folder() -> io::Result<TempDir> {
    let mut folder = tempfile::Builder::new();
    folder.prefix("betterstudio-");
    #[cfg(unix)]
    {
        folder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700));
        // Its real place. On macOS the way there goes through a link, which the sandbox doesn't show.
        folder.tempdir_in(fs::canonicalize(std::env::temp_dir())?)
    }
    #[cfg(windows)]
    folder.tempdir()
}

/// Prepares to run `script`, which reads what it is asked from `request.json` beside it
/// ([`Script::ask`]) and writes `result.json` there ([`result`]).
pub fn script(script: &str) -> io::Result<Script> {
    let folder = private_folder()?;
    fs::write(folder.path().join(SCRIPT), script)?;
    fs::create_dir(folder.path().join("temp"))?;
    Ok(Script { folder })
}

impl Script {
    /// The private folder, for what the script is to read. Never a `.blend` file as it is: only the
    /// clean copy [`crate::blend`] makes of it.
    pub fn folder(&self) -> &Path {
        self.folder.path()
    }

    /// Says what the script is asked.
    pub fn ask(&self, request: &Value) -> io::Result<()> {
        fs::write(self.folder.path().join("request.json"), request.to_string())
    }

    /// Runs it in `program`, in the system's sandbox if it has one. This is the only way to run Blender on
    /// a file.
    ///
    /// In a sandbox, a check from inside comes first, before the script opens anything. If it isn't shown
    /// that the sandbox holds, Blender ends there, and the run is [`SandboxLabel::NOT_CONFIRMED`]. If the
    /// sandbox can't be started, Blender isn't either.
    pub fn run(
        &self,
        program: &Path,
        sandbox: Sandbox,
        limits: Limits,
        stop: &Stop,
    ) -> Result<Ran, NotStarted> {
        let folder = self.folder.path();
        let Some(holder) = sandbox.0 else {
            let finished = process::run_until(self.starts(program, &[SCRIPT]), limits, stop);
            return Ok(Ran {
                finished: finished.map_err(NotStarted::Program)?,
                sandbox: SandboxLabel::NOT_ON_THIS_SYSTEM,
                checked: None,
            });
        };
        let planted = Planted::new(folder).map_err(|err| NotStarted::Sandbox {
            why: format!("the check that it holds couldn't be prepared: {err}"),
            fix: "Tell the person. If it stays like this, BetterStudio may need a fix for this computer".into(),
        })?;
        let command = self.starts(program, &[sandbox::CHECK_SCRIPT, SCRIPT]);
        let finished = holder.run(command, folder, limits, stop)?;
        let checked = planted.checked(&finished.stdout);
        Ok(Ran {
            finished,
            sandbox: if checked == Checked::Holds {
                SandboxLabel::ON
            } else {
                SandboxLabel::NOT_CONFIRMED
            },
            checked: Some(checked),
        })
    }

    /// Test-only: the command that runs it with no sandbox, for a test that puts its own around it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn command(&self, program: &Path) -> Command {
        self.starts(program, &[SCRIPT])
    }

    /// The command that runs these scripts of its folder, one after the other, in `program`: with no
    /// window, no network, none of the person's own settings or add-ons, and no script that a `.blend`
    /// file carries. A script that fails ends it with exit code 1.
    fn starts(&self, program: &Path, scripts: &[&str]) -> Command {
        let folder = self.folder.path();
        let temp = folder.join("temp");
        let mut command = Command::new(program);
        command
            .args(["--background", "--factory-startup", "--disable-autoexec"])
            .args(["--offline-mode", "--python-exit-code", "1"])
            .env("BLENDER_USER_RESOURCES", folder.join("user"))
            .current_dir(folder);
        for script in scripts {
            command.arg("--python").arg(folder.join(script));
        }
        // So that what Blender writes while it runs goes with the folder, even if it is killed.
        for name in ["TMPDIR", "TEMP", "TMP"] {
            command.env(name, &temp);
        }
        command
    }
}

/// What the script that ran in `folder` found. An error if there is nothing, it is over `most` bytes
/// ([`io::ErrorKind::FileTooLarge`]), it isn't an ordinary file, or it isn't JSON.
pub fn result<T: serde::de::DeserializeOwned>(folder: &Path, most: u64) -> io::Result<T> {
    read_json(folder, "result.json", most)
}

/// The names of all objects in the scene the script was asked about, if it came that far.
pub fn names(folder: &Path, most: u64) -> io::Result<Vec<String>> {
    read_json(folder, "names.json", most)
}

fn read_json<T: serde::de::DeserializeOwned>(
    folder: &Path,
    name: &str,
    most: u64,
) -> io::Result<T> {
    Ok(serde_json::from_slice(&folder::read(folder, name, most)?)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn versions_are_read_and_compared() {
        let said = b"Blender 5.2.5 LTS\n\tbuild date: 2026-11-24\n\tbuild hash: 5f2fd03c4701\n";
        let lts = parse_version(said).unwrap();
        assert_eq!(lts.number, (5, 2, 5));
        assert_eq!(lts.name, "5.2.5 LTS (5f2fd03c4701)");
        assert!(lts.is_supported());
        // Warnings can come first.
        let newer = parse_version(b"Something odd\nBlender 5.10.0\n").unwrap();
        assert!(newer > lts && newer.is_supported());
        let old = parse_version(b"Blender 4.5.18 LTS\n").unwrap();
        assert!(!old.is_supported());
        assert!(
            parse_version(b"Blender 6.0.0 Alpha")
                .unwrap()
                .is_supported()
        );
        for not_blender in ["", "Python 3.13.1", "Blender", "Blender five"] {
            assert_eq!(parse_version(not_blender.as_bytes()), None, "{not_blender}");
        }
    }

    #[test]
    fn a_choice_is_kept_and_a_broken_one_is_never_no_choice() {
        let home = tempfile::tempdir().unwrap();
        let file = choice_file(home.path());
        assert_eq!(read_choice(&file).unwrap(), None);
        let program = home.path().join("Blendér 5.2").join("blender");
        for program in [&program, &home.path().join("other")] {
            write_choice(&file, program).unwrap();
            assert_eq!(read_choice(&file).unwrap().as_ref(), Some(program));
        }
        for broken in ["", "{", r#"{"program":"blender"}"#, r#"{"path":"/b"}"#] {
            fs::write(&file, broken).unwrap();
            assert!(read_choice(&file).is_err(), "{broken}");
        }
    }

    #[test]
    fn blenders_folder_or_app_means_the_program_in_it() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["Blender 5.3", "Blender 5.2", "Other"] {
            let program = program_in_new(&folder.path().join(name));
            assert_eq!(program_in(&program), program, "the program itself");
        }
        let found = inside(folder.path(), "Blender");
        assert_eq!(found.len(), 2);
        assert!(found.iter().all(|program| program.is_file()));
        assert!(found[0].starts_with(folder.path().join("Blender 5.2")));
        assert!(inside(&folder.path().join("none"), "Blender").is_empty());
    }

    fn program_in_new(app: &Path) -> PathBuf {
        fs::create_dir(app).unwrap();
        let program = program_in(app);
        fs::create_dir_all(program.parent().unwrap()).unwrap();
        fs::write(&program, "").unwrap();
        program
    }

    #[cfg(unix)]
    #[test]
    fn only_the_person_can_get_into_the_private_folder() {
        use std::os::unix::fs::PermissionsExt;
        let script = script("").unwrap();
        let mode = fs::metadata(script.folder()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    #[test]
    fn a_script_runs_with_a_files_scripts_off_and_leaves_nothing() {
        let script = script("pass").unwrap();
        script.ask(&json!({ "file": "é \"x\".blend" })).unwrap();
        let folder = script.folder().to_path_buf();
        let command = script.command(Path::new("/b/blender"));
        let args: Vec<_> = command.get_args().map(|a| a.to_str().unwrap()).collect();
        let at = |arg: &str| args.iter().position(|a| *a == arg);
        assert!(at("--disable-autoexec").unwrap() < at("--python").unwrap());
        assert!(at("--factory-startup").is_some() && at("--background").is_some());
        assert!(!args.iter().any(|arg| arg.ends_with(".blend")), "{args:?}");

        assert!(result::<Value>(&folder, 100).is_err(), "nothing yet");
        fs::write(folder.join("result.json"), "[1]").unwrap();
        assert_eq!(result::<Value>(&folder, 3).unwrap(), json!([1]));
        let too_big = result::<Value>(&folder, 2).unwrap_err();
        assert_eq!(too_big.kind(), io::ErrorKind::FileTooLarge);
        drop(script);
        assert!(!folder.exists());
    }
}
