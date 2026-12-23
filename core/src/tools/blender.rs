//! Finding the Blender a tool runs. The rules are in [`betterstudio_toolkit::blender`]; here they
//! meet the project, whose folders may not hold the program.

use std::fs;
use std::path::{Path, PathBuf};

use betterstudio_protocol::{ErrorCode, OperationError};
use betterstudio_toolkit::blender::{self, OLDEST, Version};
use serde_json::json;

use super::{ToolRun, ended_early, failure};
use crate::paths::display_path;

/// What a tool that runs Blender says it needs.
pub(super) const BLENDER: (&str, &str) = (
    "blender",
    "Blender 5.2 or later. The person installs or picks it (`betterstudio blender use`).",
);

/// How to put a missing or unsuitable Blender right, for the person.
const FIX: &str = "Ask the person to install Blender 5.2 or later from https://www.blender.org, or, \
                   if it isn't in the usual place, to run `betterstudio blender use <program>` in a \
                   terminal";

/// Where to look for Blender.
#[derive(Debug, Clone)]
pub(super) struct Blenders {
    /// The file with the person's choice.
    pub choice: Option<PathBuf>,
    /// The programs in the usual places.
    pub installed: fn() -> Vec<PathBuf>,
}

impl Default for Blenders {
    fn default() -> Self {
        Self {
            choice: std::env::home_dir().map(|home| blender::choice_file(&home)),
            installed: blender::installed,
        }
    }
}

/// A Blender the tools can work with.
#[derive(Debug)]
pub(super) struct Found {
    pub program: PathBuf,
    pub version: Version,
}

impl Blenders {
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
                found.push(Found { program, version });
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
        // Nor does it say anything about the program that something else ended it.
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
        format!("{what}. {FIX}"),
        json!({ "reason": reason }),
    )
}
