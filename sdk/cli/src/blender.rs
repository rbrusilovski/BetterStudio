//! `betterstudio blender use`: the person at the computer chooses which Blender the tools run.
//!
//! It is a person's choice, never an agent's: which program runs is as much as running anything. So
//! it asks in a terminal and has no `--yes`.

use std::time::{Duration, Instant};

use betterstudio_core::paths::display_path;
use betterstudio_sdk::frontdoor::FrontDoorError;
use betterstudio_toolkit::blender::{
    OLDEST, Version, choice_file, parse_version, program_in, version, write_choice,
};
use betterstudio_toolkit::process::{self, Ended, Limits};

use crate::args::BlenderUseArgs;
use crate::connect::{ask, can_ask};
use crate::output::Output;

/// How long a program may take to say its version. The first start after an install can be slow.
const VERSION_WAIT: Duration = Duration::from_secs(30);

/// `blender use`: returns the exit code.
pub fn choose(out: Output, args: &BlenderUseArgs) -> u8 {
    match run(out, args) {
        Ok(()) => 0,
        Err(err) => out.fail(&err),
    }
}

fn run(out: Output, args: &BlenderUseArgs) -> Result<(), FrontDoorError> {
    // Before anything runs: an agent mustn't get the program started either.
    if !can_ask(out) {
        return Err(FrontDoorError::invalid(
            "blender use asks the person at the computer, so it only works in a terminal, without \
             --json; nothing was changed",
        ));
    }
    let program = program_in(&args.program);
    let program = std::fs::canonicalize(&program)
        .map_err(|err| FrontDoorError::invalid(format!("{}: {err}", program.display())))?;
    let shown = display_path(&program);
    let answer = ask(&format!(
        "Let BetterStudio's tools run {shown} as Blender, in every project on this computer? [y/N] "
    ))?;
    if !matches!(answer.to_ascii_lowercase().as_str(), "y" | "yes") {
        return Err(FrontDoorError::invalid("nothing was changed"));
    }
    let found = ask_version(&shown)?;
    if !found.is_supported() {
        let (major, minor) = OLDEST;
        return Err(FrontDoorError::invalid(format!(
            "that is Blender {}, and the tools need {major}.{minor} or later; nothing was changed",
            found.name
        )));
    }
    let home = std::env::home_dir()
        .ok_or_else(|| FrontDoorError::local("this account has no home folder"))?;
    let file = choice_file(&home);
    write_choice(&file, shown.as_ref())
        .map_err(|err| FrontDoorError::local(format!("couldn't save the choice: {err}")))?;
    out.human(&format!(
        "The tools now run Blender {}. To undo this, delete {}.",
        found.name,
        file.display()
    ));
    Ok(())
}

fn ask_version(program: &str) -> Result<Version, FrontDoorError> {
    let limits = Limits {
        ends: Instant::now() + VERSION_WAIT,
        stdout_bytes: 1024 * 1024,
        memory_bytes: Some(betterstudio_core::tools::PROGRAM_MEMORY),
    };
    let ran = process::run(version(program.as_ref()), limits)
        .map_err(|err| FrontDoorError::invalid(format!("it couldn't be started: {err}")))?;
    match ran.ended {
        Ended::Exited(status) if status.success() => parse_version(&ran.stdout),
        _ => None,
    }
    .ok_or_else(|| FrontDoorError::invalid("it doesn't answer as Blender; nothing was changed"))
}
