//! Finding the Blender a tool runs. The rules are in [`betterstudio_toolkit::blender`]; here they
//! meet the project, whose folders may not hold the program.

use std::fs;
use std::path::{Path, PathBuf};

use betterstudio_protocol::{ErrorCode, OperationError};
use betterstudio_toolkit::blender::sandbox::Sandbox;
use betterstudio_toolkit::blender::{self, OLDEST, Version};
use serde_json::json;

use super::{ToolRun, ended_early, failure};
use crate::paths::display_path;

/// What a tool that runs Blender says it needs.
pub(crate) const BLENDER: (&str, &str) = (
    "blender",
    "Blender 5.2 or later. The person installs or picks it (`betterstudio blender use`).",
);

/// How to put a missing or unsuitable Blender right, for the person.
const FIX: &str = if cfg!(windows) {
    "ask the person to install Blender 5.2 or later from https://www.blender.org in Program Files, where its \
     installer puts it and where BetterStudio's sandbox can start it. If it is there and another one is taken, \
     they can run `betterstudio blender use <program>` in a terminal"
} else {
    "ask the person to install Blender 5.2 or later from https://www.blender.org, or, if it isn't in the usual \
     place, to run `betterstudio blender use <program>` in a terminal"
};

/// Where to look for Blender.
#[derive(Debug, Clone)]
pub(super) struct Blenders {
    /// The file with the person's choice.
    pub choice: Option<PathBuf>,
    /// The programs in the usual places.
    pub installed: fn() -> Vec<PathBuf>,
    /// The sandbox it runs in. Only a test has another than [`Sandbox::of_this_system`].
    pub sandbox: fn() -> Sandbox,
}

impl Default for Blenders {
    fn default() -> Self {
        Self {
            choice: std::env::home_dir().map(|home| blender::choice_file(&home)),
            installed: blender::installed,
            sandbox: Sandbox::of_this_system,
        }
    }
}

/// What to do if no Blender is here, for a skill that needs one. It starts no program, so one that turns
/// out to be too old is only refused when a tool runs.
pub(crate) fn missing() -> Option<String> {
    (!Blenders::default().is_one_here()).then(|| FIX.into())
}

/// A Blender the tools can work with.
#[derive(Debug)]
pub(super) struct Found {
    pub program: PathBuf,
    pub version: Version,
    pub sandbox: Sandbox,
}

impl Found {
    /// What an answer that came from it depends on, for [`reuse::key`](super::reuse::key). The sandbox
    /// is part of it: an answer made without one never counts for a run with one.
    pub(super) fn depends_on(&self) -> [String; 3] {
        let sandbox = if self.sandbox.label().on {
            "in a sandbox"
        } else {
            "in no sandbox"
        };
        [
            display_path(&self.program),
            self.version.name.clone(),
            sandbox.into(),
        ]
    }
}

impl Blenders {
    /// Whether the person's choice, or else any in the usual places, is there.
    fn is_one_here(&self) -> bool {
        match self.choice.as_deref().map(blender::read_choice) {
            Some(Err(_)) => false,
            Some(Ok(Some(chosen))) => chosen.is_file(),
            Some(Ok(None)) | None => !(self.installed)().is_empty(),
        }
    }

    /// The Blender to run: the one the person chose, or else the newest installed one. It is looked
    /// for, and asked its version, at every run, so an update counts at once.
    pub(super) fn find(&self, run: &ToolRun<'_>) -> Result<Found, OperationError> {
        let chosen = self.chosen(run)?;
        let programs = match &chosen {
            Some(program) => vec![program.clone()],
            None => (self.installed)(),
        };
        let mut found: Vec<Found> = Vec::new();
        for program in programs {
            let Ok(program) = fs::canonicalize(program) else {
                continue;
            };
            // Blender doesn't take Windows's `\\?\` spelling everywhere.
            let program = PathBuf::from(display_path(&program));
            if in_project(run, &program)? {
                if chosen.is_some() {
                    return Err(unavailable(
                        "blender_in_project",
                        "the Blender the person chose is inside the project, where an agent could \
                         change it, so it isn't run",
                    ));
                }
                continue;
            }
            if let Some(version) = ask_version(run, &program)? {
                let sandbox = (self.sandbox)();
                found.push(Found {
                    program,
                    version,
                    sandbox,
                });
            }
        }
        match found.into_iter().max_by(|a, b| a.version.cmp(&b.version)) {
            Some(found) if found.version.is_supported() => Ok(found),
            Some(old) => {
                let (major, minor) = OLDEST;
                Err(unavailable(
                    "blender_too_old",
                    &format!(
                        "it needs Blender {major}.{minor} or later, and the one here is {}",
                        old.version.name
                    ),
                ))
            }
            None if chosen.is_some() => Err(unavailable(
                "not_blender",
                "the program the person chose as Blender isn't there, or doesn't answer as Blender",
            )),
            None => Err(unavailable(
                "program_missing",
                "Blender isn't installed on this computer, or not in the usual place",
            )),
        }
    }

    fn chosen(&self, run: &ToolRun<'_>) -> Result<Option<PathBuf>, OperationError> {
        let Some(file) = &self.choice else {
            return Ok(None);
        };
        // A project may name odd extra folders, and an agent may write in them.
        if let Ok(real) = fs::canonicalize(file)
            && in_project(run, &real)?
        {
            return Err(unavailable(
                "blender_in_project",
                "the file with the person's choice of Blender is inside the project, where an agent \
                 could change it",
            ));
        }
        blender::read_choice(file).map_err(|err| {
            unavailable(
                "blender_choice_unreadable",
                &format!("the person's choice of Blender can't be read ({err})"),
            )
        })
    }
}

fn in_project(run: &ToolRun<'_>, path: &Path) -> Result<bool, OperationError> {
    let project = run.ctx().project_session()?.project();
    // Both are compared with their links resolved.
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    Ok(project
        .roots()
        .folders()
        .any(|folder| path.starts_with(folder)))
}

/// `None` if it can't be run or isn't Blender.
fn ask_version(run: &ToolRun<'_>, program: &Path) -> Result<Option<Version>, OperationError> {
    match run.program(blender::version(program)) {
        Ok(output) => Ok(blender::parse_version(&output.stdout)),
        // Nor does a signal that ended it say anything about the program.
        Err(err) if ended_early(&err) || err.retriable => Err(err),
        Err(_) => {
            // It may have failed just as the run ended, and then it says nothing about the program.
            run.check_time()?;
            Ok(None)
        }
    }
}

fn unavailable(reason: &str, what: &str) -> OperationError {
    failure(
        ErrorCode::CapabilityUnavailable,
        format!("{what}: {FIX}"),
        json!({ "reason": reason }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blender_is_here_if_the_chosen_one_is_or_else_any_installed_one() {
        let home = tempfile::tempdir().unwrap();
        let (choice, program) = (home.path().join("choice"), home.path().join("blender"));
        let is_here = |installed| {
            let choice = Some(choice.clone());
            Blenders {
                choice,
                installed,
                ..Blenders::default()
            }
            .is_one_here()
        };
        let (none, one): (fn() -> _, fn() -> _) = (Vec::new, || vec!["blender".into()]);
        assert!(!is_here(none) && is_here(one));
        // Another one isn't run in place of the person's choice.
        blender::write_choice(&choice, &program).unwrap();
        assert!(!is_here(one));
        fs::write(&program, "").unwrap();
        assert!(is_here(none));
        fs::write(&choice, "{").unwrap();
        assert!(!is_here(one));
    }
}
