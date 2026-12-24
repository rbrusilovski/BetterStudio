//! macOS: `/usr/bin/sandbox-exec` with a profile of our own, `macos.sb` (decision 0020, rule 3).
//!
//! `sandbox-exec` puts itself in the sandbox and then becomes Blender. So the process that is watched and
//! stopped is Blender itself, the sandbox ends with it, and nothing of it is left on the computer. If it
//! can't put itself in the sandbox, it ends before it becomes Blender.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::{Holder, NotStarted};
use crate::process::{Ended, Finished, Limits, Stop, ended_by_a_signal, run_until};

const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

const PROFILE: &str = include_str!("macos.sb");

const NEEDS_A_FIX: &str = "Running it again won't help. Tell the person: BetterStudio needs a fix, perhaps \
                           because macOS or Blender was updated";

/// What holds Blender on macOS.
pub(super) fn holder() -> Option<&'static dyn Holder> {
    Some(&SandboxExec)
}

#[derive(Debug)]
struct SandboxExec;

impl Holder for SandboxExec {
    fn run(
        &self,
        blender: Command,
        folder: &Path,
        limits: Limits,
        stop: &Stop,
    ) -> Result<Finished, NotStarted> {
        let finished = run_until(held(&blender, folder)?, limits, stop)
            .map_err(|err| not_started(format!("{SANDBOX_EXEC} didn't start: {err}")))?;
        match why_nothing_ran(&finished) {
            Some(why) => Err(why),
            None => Ok(finished),
        }
    }
}

fn not_started(why: String) -> NotStarted {
    NotStarted::Sandbox {
        why,
        fix: NEEDS_A_FIX.into(),
    }
}

/// The command that runs `blender` in the sandbox, where it may use only its app and `folder`.
fn held(blender: &Command, folder: &Path) -> Result<Command, NotStarted> {
    let place = |path: &Path| {
        real(path).map_err(|err| not_started(format!("{} can't be opened: {err}", path.display())))
    };
    let program = place(Path::new(blender.get_program()))?;
    let Some(app) = app_of(&program) else {
        return Err(NotStarted::Sandbox {
            why: format!(
                "it opens Blender's app to Blender and nothing around it, and {} isn't in an app",
                program.display()
            ),
            fix: "Ask the person to run `betterstudio blender use <app>` in a terminal, with the app itself, \
                  such as /Applications/Blender.app"
                .into(),
        });
    };
    let mut command = Command::new(SANDBOX_EXEC);
    command.args(["-p", PROFILE]);
    // Given beside the profile, never written into it: a path may hold anything.
    for (name, path) in [
        ("PROGRAM", &*program),
        ("APP", app),
        ("RUN", &*place(folder)?),
    ] {
        let mut value = OsString::from(format!("{name}="));
        value.push(path);
        command.arg("-D").arg(value);
    }
    command.arg(&program).args(blender.get_args());
    for (name, value) in blender.get_envs() {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
    if let Some(folder) = blender.get_current_dir() {
        command.current_dir(folder);
    }
    Ok(command)
}

/// The path as macOS itself has it, with every link followed: the sandbox compares with that one.
fn real(path: &Path) -> io::Result<PathBuf> {
    let path = rustix::fs::getpath(File::open(path)?)?;
    Ok(OsString::from_vec(path.into_bytes()).into())
}

/// What is in the app that holds `program`, if it is where an app's own program is. Never a folder around
/// anything else: Blender may read all that is in it.
fn app_of(program: &Path) -> Option<&Path> {
    let inside = program.parent()?.parent()?;
    let is_app = program.parent()?.file_name()? == "MacOS"
        && inside.file_name()? == "Contents"
        && inside.parent()?.extension()? == OsStr::new("app");
    is_app.then_some(inside)
}

/// Why neither Blender nor the check in it got anywhere, if that is so: it failed and never said a word.
/// The check always says one before the file is opened, and nothing can take that back, so the file has no
/// part in this.
fn why_nothing_ran(finished: &Finished) -> Option<NotStarted> {
    let Ended::Exited(status) = finished.ended else {
        return None;
    };
    // If something still holds its output, what it said may not have come through.
    let was_silent = finished.stdout.is_empty() && finished.all_gone;
    if status.success() || !was_silent || ended_by_a_signal(status).is_some() {
        return None;
    }
    let said = String::from_utf8_lossy(&finished.stderr);
    let Some(why) = said
        .lines()
        .find_map(|line| line.strip_prefix("sandbox-exec: "))
    else {
        return Some(not_started(format!(
            "Blender ended in it before it said a word ({status}), so it may keep something from Blender \
             that Blender needs"
        )));
    };
    let why = format!("sandbox-exec says {why:?}");
    if why.contains("sandbox_apply") {
        return Some(NotStarted::Sandbox {
            why,
            fix: "macOS starts no sandbox inside another. If an agent's own sandbox started BetterStudio, \
                  the person can run `betterstudio daemon stop`, and BetterStudio can then be used from \
                  outside that sandbox"
                .into(),
        });
    }
    Some(not_started(why))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_apps_own_program_opens_a_folder() {
        for (program, expected) in [
            (
                "/Applications/Blender 5.3.app/Contents/MacOS/Blender",
                Some("/Applications/Blender 5.3.app/Contents"),
            ),
            ("/Users/me/blender", None),
            ("/blender", None),
            ("/Users/me/Contents/MacOS/Blender", None),
            ("/Users/me/Blender.app/MacOS/Blender", None),
            ("/Users/me/Blender.app/Contents/Resources/Blender", None),
            ("/Contents/MacOS/Blender", None),
        ] {
            let found = app_of(Path::new(program));
            assert_eq!(found, expected.map(Path::new), "{program}");
        }
    }
}
